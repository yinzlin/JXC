#![cfg(feature = "sqlite")]

use std::collections::BTreeSet;

use async_trait::async_trait;
use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};

use jxc_application::{AppError, ChangeReservation, ReserveStock, StockReservationRepository};
use jxc_contracts::StockReservationEventDto;
use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteStockReservationRepository {
    pool: SqlitePool,
}

impl SqliteStockReservationRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StockReservationRepository for SqliteStockReservationRepository {
    async fn reserve(&self, command: &ReserveStock) -> Result<StockReservation, AppError> {
        if command.quantity.raw() <= 0 {
            return Err(AppError::validation("预占数量必须大于 0"));
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        if let Some(existing) =
            find_request(&mut tx, command.tenant_id, &command.request_key).await?
        {
            ensure_operation(&existing, "reserve", None)?;
            let mut reservation =
                load_tx(&mut tx, command.tenant_id, existing.reservation_id).await?;
            apply_replay_snapshot(&mut reservation, &existing);
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(reservation);
        }
        let goods_flags = sqlx::query(
            "SELECT g.track_inventory,g.is_service FROM skus s \
             JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
             WHERE s.tenant_id=?1 AND s.id=?2",
        )
        .bind(command.tenant_id.to_string())
        .bind(command.sku_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::from(DomainError::not_found("SKU 不存在")))?;
        let track_inventory =
            support::integer(&goods_flags, "track_inventory").map_err(AppError::from)?;
        let is_service = support::integer(&goods_flags, "is_service").map_err(AppError::from)?;
        if track_inventory == 0 || is_service == 1 {
            return Err(AppError::validation("服务类或不跟踪库存的商品不能预占"));
        }

        sqlx::query(
            "INSERT INTO stocks \
             (id,tenant_id,warehouse_id,sku_id,batch_no,qty,reserved_qty,avg_cost,total_amount, \
              version,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,?5,0,0,0,0,0,?6,?6) \
             ON CONFLICT (tenant_id,warehouse_id,sku_id,batch_no) DO NOTHING",
        )
        .bind(StockId::new().to_string())
        .bind(command.tenant_id.to_string())
        .bind(command.warehouse_id.to_string())
        .bind(command.sku_id.to_string())
        .bind(&command.batch_no)
        .bind(support::timestamp(command.occurred_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        let stock = sqlx::query(
            "SELECT id,qty,reserved_qty,version FROM stocks \
             WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3 AND batch_no=?4",
        )
        .bind(command.tenant_id.to_string())
        .bind(command.warehouse_id.to_string())
        .bind(command.sku_id.to_string())
        .bind(&command.batch_no)
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let stock_id = stock_id(&stock)?;
        let quantity = Qty4::from_raw(support::integer(&stock, "qty").map_err(AppError::from)?);
        let reserved =
            Qty4::from_raw(support::integer(&stock, "reserved_qty").map_err(AppError::from)?);
        let version = support::integer(&stock, "version").map_err(AppError::from)?;
        let available = quantity.checked_sub(reserved)?;
        if available < command.quantity {
            return Err(AppError::from(DomainError::InsufficientStock {
                available: available.to_string(),
                requested: command.quantity.to_string(),
            }));
        }

        let reservation = StockReservation::new(
            command.tenant_id,
            stock_id,
            command.warehouse_id,
            command.sku_id,
            command.batch_no.clone(),
            command.source_type.clone(),
            command.source_id.clone(),
            command.quantity,
            command.occurred_at,
        )?;
        let updated = sqlx::query(
            "UPDATE stocks SET reserved_qty=reserved_qty+?3,version=version+1,updated_at=?4 \
             WHERE tenant_id=?1 AND id=?2 AND version=?5",
        )
        .bind(command.tenant_id.to_string())
        .bind(stock_id.to_string())
        .bind(command.quantity.raw())
        .bind(support::timestamp(command.occurred_at))
        .bind(version)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if updated.rows_affected() != 1 {
            return Err(AppError::conflict("库存行已被其他事务修改，请重试"));
        }
        insert_reservation(&mut tx, &reservation).await?;
        insert_event(
            &mut tx,
            &reservation,
            "reserve",
            command.quantity,
            &command.request_key,
            command.occurred_at,
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(reservation)
    }

    async fn release(&self, command: &ChangeReservation) -> Result<StockReservation, AppError> {
        change(&self.pool, command).await
    }

    async fn consume(&self, command: &ChangeReservation) -> Result<StockReservation, AppError> {
        consume(&self.pool, command).await
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: StockReservationId,
    ) -> Result<Option<StockReservation>, AppError> {
        let row = sqlx::query("SELECT * FROM stock_reservations WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(InfraError::from)?;
        row.as_ref()
            .map(map_reservation)
            .transpose()
            .map_err(AppError::from)
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        warehouse_id: Option<WarehouseId>,
        sku_id: Option<SkuId>,
        active_only: bool,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockReservation>, AppError> {
        let mut query =
            QueryBuilder::<Sqlite>::new("SELECT * FROM stock_reservations WHERE tenant_id=");
        query.push_bind(tenant_id.to_string());
        if let Some(ids) = warehouse_ids {
            query.push(" AND warehouse_id IN (");
            let mut separated = query.separated(", ");
            for id in ids {
                separated.push_bind(id.to_string());
            }
            separated.push_unseparated(")");
        }
        if let Some(warehouse_id) = warehouse_id {
            query
                .push(" AND warehouse_id=")
                .push_bind(warehouse_id.to_string());
        }
        if let Some(sku_id) = sku_id {
            query.push(" AND sku_id=").push_bind(sku_id.to_string());
        }
        if active_only {
            query.push(" AND status='active'");
        }
        query
            .push(" ORDER BY created_at DESC,id DESC LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        rows.iter()
            .map(map_reservation)
            .map(|result| result.map_err(AppError::from))
            .collect()
    }

    async fn list_events(
        &self,
        tenant_id: TenantId,
        reservation_id: StockReservationId,
    ) -> Result<Vec<StockReservationEventDto>, AppError> {
        let rows = sqlx::query(
            "SELECT id,reservation_id,operation,qty,remaining_after,request_key,created_at \
             FROM stock_reservation_events WHERE tenant_id=?1 AND reservation_id=?2 \
             ORDER BY created_at,id",
        )
        .bind(tenant_id.to_string())
        .bind(reservation_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.iter()
            .map(map_event)
            .map(|result| result.map_err(AppError::from))
            .collect()
    }
}

async fn change(
    pool: &SqlitePool,
    command: &ChangeReservation,
) -> Result<StockReservation, AppError> {
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(InfraError::from)?;
    if let Some(existing) = find_request(&mut tx, command.tenant_id, &command.request_key).await? {
        ensure_operation(&existing, "release", Some(command.reservation_id))?;
        let mut reservation = load_tx(&mut tx, command.tenant_id, command.reservation_id).await?;
        apply_replay_snapshot(&mut reservation, &existing);
        tx.commit().await.map_err(InfraError::from)?;
        return Ok(reservation);
    }

    let row = sqlx::query("SELECT * FROM stock_reservations WHERE tenant_id=?1 AND id=?2")
        .bind(command.tenant_id.to_string())
        .bind(command.reservation_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::not_found("库存预占记录不存在"))?;
    let mut reservation = map_reservation(&row)?;
    let quantity = command.quantity.unwrap_or(reservation.remaining);
    reservation.apply_release(quantity)?;

    let stock = sqlx::query("SELECT reserved_qty,version FROM stocks WHERE tenant_id=?1 AND id=?2")
        .bind(command.tenant_id.to_string())
        .bind(reservation.stock_id.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    let reserved =
        Qty4::from_raw(support::integer(&stock, "reserved_qty").map_err(AppError::from)?);
    let version = support::integer(&stock, "version").map_err(AppError::from)?;
    if reserved < quantity {
        return Err(AppError::conflict(
            "库存预占汇总小于本次变更数量，账簿可能已损坏",
        ));
    }
    let updated = sqlx::query(
        "UPDATE stocks SET reserved_qty=reserved_qty-?3,version=version+1,updated_at=?4 \
         WHERE tenant_id=?1 AND id=?2 AND version=?5",
    )
    .bind(command.tenant_id.to_string())
    .bind(reservation.stock_id.to_string())
    .bind(quantity.raw())
    .bind(support::timestamp(command.occurred_at))
    .bind(version)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict("库存行已被其他事务修改，请重试"));
    }

    let updated = sqlx::query(
        "UPDATE stock_reservations SET remaining_qty=?3,status=?4,updated_at=?5 \
         WHERE tenant_id=?1 AND id=?2 AND status='active'",
    )
    .bind(command.tenant_id.to_string())
    .bind(reservation.id.to_string())
    .bind(reservation.remaining.raw())
    .bind(reservation.status.as_str())
    .bind(support::timestamp(command.occurred_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict("预占记录已被其他操作修改，请重试"));
    }
    insert_event(
        &mut tx,
        &reservation,
        "release",
        quantity,
        &command.request_key,
        command.occurred_at,
    )
    .await?;
    tx.commit().await.map_err(InfraError::from)?;
    Ok(reservation)
}

async fn consume(
    pool: &SqlitePool,
    command: &ChangeReservation,
) -> Result<StockReservation, AppError> {
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(InfraError::from)?;
    if let Some(existing) = find_request(&mut tx, command.tenant_id, &command.request_key).await? {
        ensure_operation(&existing, "consume", Some(command.reservation_id))?;
        let mut reservation = load_tx(&mut tx, command.tenant_id, command.reservation_id).await?;
        apply_replay_snapshot(&mut reservation, &existing);
        tx.commit().await.map_err(InfraError::from)?;
        return Ok(reservation);
    }
    let row = sqlx::query("SELECT * FROM stock_reservations WHERE tenant_id=?1 AND id=?2")
        .bind(command.tenant_id.to_string())
        .bind(command.reservation_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::not_found("库存预占记录不存在"))?;
    let mut reservation = map_reservation(&row)?;
    let quantity = command.quantity.unwrap_or(reservation.remaining);
    reservation.apply_consumption(quantity)?;

    let entry = jxc_application::LedgerEntry {
        tenant_id: command.tenant_id,
        warehouse_id: reservation.warehouse_id,
        sku_id: reservation.sku_id,
        batch_no: reservation.batch_no.clone(),
        expire_date: None,
        direction: jxc_application::LedgerDirection::Out,
        movement_type: "reservation_consumption".into(),
        quantity,
        unit_cost: Price6::ZERO,
        cost_override: None,
        cost_layer_id: None,
        allow_negative_stock: false,
        expired_release: false,
        released_reserved_quantity: quantity,
        reference_type: "stock_reservation".into(),
        reference_id: reservation.id.to_string(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: format!("{}:{}", reservation.id, command.request_key),
        request_key: command.request_key.clone(),
        occurred_at: command.occurred_at,
    };
    crate::ledger_sqlite::post_in_transaction(&mut tx, &entry).await?;

    let updated = sqlx::query(
        "UPDATE stock_reservations SET remaining_qty=?3,status=?4,updated_at=?5 \
         WHERE tenant_id=?1 AND id=?2 AND status='active'",
    )
    .bind(command.tenant_id.to_string())
    .bind(reservation.id.to_string())
    .bind(reservation.remaining.raw())
    .bind(reservation.status.as_str())
    .bind(support::timestamp(command.occurred_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict("预占记录已被其他操作修改，请重试"));
    }
    insert_event(
        &mut tx,
        &reservation,
        "consume",
        quantity,
        &command.request_key,
        command.occurred_at,
    )
    .await?;
    tx.commit().await.map_err(InfraError::from)?;
    Ok(reservation)
}

#[derive(Debug)]
struct RequestRecord {
    operation: String,
    reservation_id: StockReservationId,
    remaining_after: Qty4,
    created_at: chrono::DateTime<chrono::Utc>,
}

fn apply_replay_snapshot(reservation: &mut StockReservation, record: &RequestRecord) {
    reservation.remaining = record.remaining_after;
    reservation.status = match record.operation.as_str() {
        "release" if record.remaining_after.is_zero() => ReservationStatus::Released,
        "consume" if record.remaining_after.is_zero() => ReservationStatus::Consumed,
        _ => ReservationStatus::Active,
    };
    reservation.updated_at = record.created_at;
}

async fn find_request(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    key: &str,
) -> Result<Option<RequestRecord>, AppError> {
    let row = sqlx::query(
        "SELECT operation,reservation_id,remaining_after,created_at \
         FROM stock_reservation_events WHERE tenant_id=?1 AND request_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    row.map(|row| -> Result<RequestRecord, InfraError> {
        let reservation_id = support::text(&row, "reservation_id")?;
        Ok(RequestRecord {
            operation: support::text(&row, "operation")?,
            reservation_id: parse_id(&reservation_id, "预占 ID")?.into(),
            remaining_after: Qty4::from_raw(support::integer(&row, "remaining_after")?),
            created_at: support::datetime(&row, "created_at")?,
        })
    })
    .transpose()
    .map_err(AppError::from)
}

fn ensure_operation(
    record: &RequestRecord,
    expected: &str,
    reservation_id: Option<StockReservationId>,
) -> Result<(), AppError> {
    if record.operation != expected || reservation_id.is_some_and(|id| id != record.reservation_id)
    {
        return Err(AppError::conflict("幂等键已用于其他预占操作"));
    }
    Ok(())
}

async fn load_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    id: StockReservationId,
) -> Result<StockReservation, AppError> {
    let row = sqlx::query("SELECT * FROM stock_reservations WHERE tenant_id=?1 AND id=?2")
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::not_found("库存预占记录不存在"))?;
    map_reservation(&row).map_err(AppError::from)
}

async fn insert_reservation(
    tx: &mut sqlx::SqliteConnection,
    reservation: &StockReservation,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO stock_reservations \
         (id,tenant_id,stock_id,warehouse_id,sku_id,batch_no,source_type,source_id,qty, \
          remaining_qty,status,created_at,updated_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?12)",
    )
    .bind(reservation.id.to_string())
    .bind(reservation.tenant_id.to_string())
    .bind(reservation.stock_id.to_string())
    .bind(reservation.warehouse_id.to_string())
    .bind(reservation.sku_id.to_string())
    .bind(&reservation.batch_no)
    .bind(&reservation.source_type)
    .bind(&reservation.source_id)
    .bind(reservation.quantity.raw())
    .bind(reservation.remaining.raw())
    .bind(reservation.status.as_str())
    .bind(support::timestamp(reservation.created_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn insert_event(
    tx: &mut sqlx::SqliteConnection,
    reservation: &StockReservation,
    operation: &str,
    quantity: Qty4,
    request_key: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO stock_reservation_events \
         (id,tenant_id,reservation_id,operation,qty,remaining_after,request_key,created_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
    )
    .bind(StockReservationEventId::new().to_string())
    .bind(reservation.tenant_id.to_string())
    .bind(reservation.id.to_string())
    .bind(operation)
    .bind(quantity.raw())
    .bind(reservation.remaining.raw())
    .bind(request_key)
    .bind(support::timestamp(now))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

fn stock_id(row: &sqlx::sqlite::SqliteRow) -> Result<StockId, InfraError> {
    let value: String = row.try_get("id")?;
    Ok(parse_id(&value, "库存 ID")?.into())
}

fn parse_id(value: &str, label: &str) -> Result<uuid::Uuid, InfraError> {
    value
        .parse()
        .map_err(|error| InfraError::message(format!("无效{label}: {error}")))
}

fn map_reservation(row: &sqlx::sqlite::SqliteRow) -> Result<StockReservation, InfraError> {
    let status_text: String = row.try_get("status")?;
    let status = ReservationStatus::parse(&status_text)
        .ok_or_else(|| InfraError::message(format!("未知预占状态: {status_text}")))?;
    Ok(StockReservation {
        id: parse_id(&row.try_get::<String, _>("id")?, "预占 ID")?.into(),
        tenant_id: parse_id(&row.try_get::<String, _>("tenant_id")?, "租户 ID")?.into(),
        stock_id: parse_id(&row.try_get::<String, _>("stock_id")?, "库存 ID")?.into(),
        warehouse_id: parse_id(&row.try_get::<String, _>("warehouse_id")?, "仓库 ID")?.into(),
        sku_id: parse_id(&row.try_get::<String, _>("sku_id")?, "SKU ID")?.into(),
        batch_no: row.try_get("batch_no")?,
        source_type: row.try_get("source_type")?,
        source_id: row.try_get("source_id")?,
        quantity: Qty4::from_raw(row.try_get("qty")?),
        remaining: Qty4::from_raw(row.try_get("remaining_qty")?),
        status,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

fn map_event(row: &sqlx::sqlite::SqliteRow) -> Result<StockReservationEventDto, InfraError> {
    Ok(StockReservationEventDto {
        id: parse_id(&row.try_get::<String, _>("id")?, "预占事件 ID")?,
        reservation_id: parse_id(&row.try_get::<String, _>("reservation_id")?, "预占 ID")?,
        operation: row.try_get("operation")?,
        quantity: Qty4::from_raw(row.try_get::<i64, _>("qty")?).to_string(),
        remaining_after: Qty4::from_raw(row.try_get::<i64, _>("remaining_after")?).to_string(),
        request_key: row.try_get("request_key")?,
        created_at: support::datetime(row, "created_at")?,
    })
}
