#![cfg(feature = "postgres")]

use std::collections::BTreeSet;

use async_trait::async_trait;
use sqlx::{PgPool, Postgres, QueryBuilder, Row};

use jxc_application::{
    AppError, ChangeReservation, LedgerDirection, LedgerEntry, ReserveStock,
    StockReservationRepository,
};
use jxc_contracts::StockReservationEventDto;
use jxc_domain::*;

use crate::{error::InfraError, ledger_pg::post_in_transaction};

pub struct PgStockReservationRepository {
    pool: PgPool,
}

impl PgStockReservationRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StockReservationRepository for PgStockReservationRepository {
    async fn reserve(&self, command: &ReserveStock) -> Result<StockReservation, AppError> {
        if command.quantity.raw() <= 0 {
            return Err(AppError::validation("预占数量必须大于 0"));
        }
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
             WHERE s.tenant_id=$1 AND s.id=$2",
        )
        .bind(command.tenant_id.as_uuid())
        .bind(command.sku_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::from(DomainError::not_found("SKU 不存在")))?;
        let track_inventory: bool = goods_flags
            .try_get("track_inventory")
            .map_err(InfraError::from)?;
        let is_service: bool = goods_flags
            .try_get("is_service")
            .map_err(InfraError::from)?;
        if !track_inventory || is_service {
            return Err(AppError::validation("服务类或不跟踪库存的商品不能预占"));
        }

        sqlx::query(
            "INSERT INTO stocks \
             (id,tenant_id,warehouse_id,sku_id,batch_no,qty,reserved_qty,avg_cost,total_amount, \
              version,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,0,0,0,0,0,$6,$6) \
             ON CONFLICT (tenant_id,warehouse_id,sku_id,batch_no) DO NOTHING",
        )
        .bind(StockId::new().as_uuid())
        .bind(command.tenant_id.as_uuid())
        .bind(command.warehouse_id.as_uuid())
        .bind(command.sku_id.as_uuid())
        .bind(&command.batch_no)
        .bind(command.occurred_at)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        // Re-check after waiting for the stock row: a concurrent retry may
        // have committed the same request while this transaction was waiting.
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

        let stock = sqlx::query(
            "SELECT id,qty,reserved_qty FROM stocks \
             WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4 FOR UPDATE",
        )
        .bind(command.tenant_id.as_uuid())
        .bind(command.warehouse_id.as_uuid())
        .bind(command.sku_id.as_uuid())
        .bind(&command.batch_no)
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let stock_id: uuid::Uuid = stock.try_get("id").map_err(InfraError::from)?;
        let quantity = read_qty(&stock, "qty")?;
        let reserved = read_qty(&stock, "reserved_qty")?;
        let available = quantity.checked_sub(reserved)?;
        if available < command.quantity {
            return Err(AppError::from(DomainError::InsufficientStock {
                available: available.to_string(),
                requested: command.quantity.to_string(),
            }));
        }

        let reservation = StockReservation::new(
            command.tenant_id,
            stock_id.into(),
            command.warehouse_id,
            command.sku_id,
            command.batch_no.clone(),
            command.source_type.clone(),
            command.source_id.clone(),
            command.quantity,
            command.occurred_at,
        )?;
        let updated = sqlx::query(
            "UPDATE stocks SET reserved_qty=reserved_qty+$3,version=version+1,updated_at=$4 \
             WHERE tenant_id=$1 AND id=$2",
        )
        .bind(command.tenant_id.as_uuid())
        .bind(stock_id)
        .bind(command.quantity.to_decimal())
        .bind(command.occurred_at)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if updated.rows_affected() != 1 {
            return Err(AppError::conflict("库存行更新失败"));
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
        let row = sqlx::query("SELECT * FROM stock_reservations WHERE tenant_id=$1 AND id=$2")
            .bind(tenant_id.as_uuid())
            .bind(id.as_uuid())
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
            QueryBuilder::<Postgres>::new("SELECT * FROM stock_reservations WHERE tenant_id=");
        query.push_bind(tenant_id.as_uuid());
        if let Some(ids) = warehouse_ids {
            query.push(" AND warehouse_id IN (");
            let mut separated = query.separated(", ");
            for id in ids {
                separated.push_bind(id.as_uuid());
            }
            separated.push_unseparated(")");
        }
        if let Some(warehouse_id) = warehouse_id {
            query
                .push(" AND warehouse_id=")
                .push_bind(warehouse_id.as_uuid());
        }
        if let Some(sku_id) = sku_id {
            query.push(" AND sku_id=").push_bind(sku_id.as_uuid());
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
             FROM stock_reservation_events WHERE tenant_id=$1 AND reservation_id=$2 \
             ORDER BY created_at,id",
        )
        .bind(tenant_id.as_uuid())
        .bind(reservation_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.iter()
            .map(map_event)
            .map(|result| result.map_err(AppError::from))
            .collect()
    }
}

async fn change(pool: &PgPool, command: &ChangeReservation) -> Result<StockReservation, AppError> {
    let mut tx = pool.begin().await.map_err(InfraError::from)?;
    if let Some(existing) = find_request(&mut tx, command.tenant_id, &command.request_key).await? {
        ensure_operation(&existing, "release", Some(command.reservation_id))?;
        let mut reservation = load_tx(&mut tx, command.tenant_id, command.reservation_id).await?;
        apply_replay_snapshot(&mut reservation, &existing);
        tx.commit().await.map_err(InfraError::from)?;
        return Ok(reservation);
    }
    let row = lock_reservation(&mut tx, command.tenant_id, command.reservation_id).await?;
    if let Some(existing) = find_request(&mut tx, command.tenant_id, &command.request_key).await? {
        ensure_operation(&existing, "release", Some(command.reservation_id))?;
        let mut reservation = load_tx(&mut tx, command.tenant_id, command.reservation_id).await?;
        apply_replay_snapshot(&mut reservation, &existing);
        tx.commit().await.map_err(InfraError::from)?;
        return Ok(reservation);
    }
    let mut reservation = map_reservation(&row)?;
    let quantity = command.quantity.unwrap_or(reservation.remaining);
    reservation.apply_release(quantity)?;

    sqlx::query(
        "UPDATE stocks SET reserved_qty=reserved_qty-$3,version=version+1,updated_at=$4 \
         WHERE tenant_id=$1 AND id=$2",
    )
    .bind(command.tenant_id.as_uuid())
    .bind(reservation.stock_id.as_uuid())
    .bind(quantity.to_decimal())
    .bind(command.occurred_at)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    update_reservation(&mut tx, &reservation, command.occurred_at).await?;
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

async fn consume(pool: &PgPool, command: &ChangeReservation) -> Result<StockReservation, AppError> {
    let mut tx = pool.begin().await.map_err(InfraError::from)?;
    if let Some(existing) = find_request(&mut tx, command.tenant_id, &command.request_key).await? {
        ensure_operation(&existing, "consume", Some(command.reservation_id))?;
        let mut reservation = load_tx(&mut tx, command.tenant_id, command.reservation_id).await?;
        apply_replay_snapshot(&mut reservation, &existing);
        tx.commit().await.map_err(InfraError::from)?;
        return Ok(reservation);
    }
    let row = lock_reservation(&mut tx, command.tenant_id, command.reservation_id).await?;
    if let Some(existing) = find_request(&mut tx, command.tenant_id, &command.request_key).await? {
        ensure_operation(&existing, "consume", Some(command.reservation_id))?;
        let mut reservation = load_tx(&mut tx, command.tenant_id, command.reservation_id).await?;
        apply_replay_snapshot(&mut reservation, &existing);
        tx.commit().await.map_err(InfraError::from)?;
        return Ok(reservation);
    }
    let mut reservation = map_reservation(&row)?;
    let quantity = command.quantity.unwrap_or(reservation.remaining);
    reservation.apply_consumption(quantity)?;
    let entry = LedgerEntry {
        tenant_id: command.tenant_id,
        warehouse_id: reservation.warehouse_id,
        sku_id: reservation.sku_id,
        batch_no: reservation.batch_no.clone(),
        expire_date: None,
        direction: LedgerDirection::Out,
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
    post_in_transaction(&mut tx, &entry).await?;
    update_reservation(&mut tx, &reservation, command.occurred_at).await?;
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
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    key: &str,
) -> Result<Option<RequestRecord>, AppError> {
    let row = sqlx::query(
        "SELECT operation,reservation_id,remaining_after,created_at \
         FROM stock_reservation_events WHERE tenant_id=$1 AND request_key=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    row.map(|row| -> Result<RequestRecord, InfraError> {
        Ok(RequestRecord {
            operation: row.try_get("operation")?,
            reservation_id: row.try_get::<uuid::Uuid, _>("reservation_id")?.into(),
            remaining_after: read_qty(&row, "remaining_after")?,
            created_at: row.try_get("created_at")?,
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
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    id: StockReservationId,
) -> Result<StockReservation, AppError> {
    let row = sqlx::query("SELECT * FROM stock_reservations WHERE tenant_id=$1 AND id=$2")
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::not_found("库存预占记录不存在"))?;
    map_reservation(&row).map_err(AppError::from)
}

async fn lock_reservation(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    id: StockReservationId,
) -> Result<sqlx::postgres::PgRow, AppError> {
    sqlx::query("SELECT * FROM stock_reservations WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::not_found("库存预占记录不存在"))
}

async fn insert_reservation(
    tx: &mut sqlx::PgConnection,
    reservation: &StockReservation,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO stock_reservations \
         (id,tenant_id,stock_id,warehouse_id,sku_id,batch_no,source_type,source_id,qty, \
          remaining_qty,status,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$12)",
    )
    .bind(reservation.id.as_uuid())
    .bind(reservation.tenant_id.as_uuid())
    .bind(reservation.stock_id.as_uuid())
    .bind(reservation.warehouse_id.as_uuid())
    .bind(reservation.sku_id.as_uuid())
    .bind(&reservation.batch_no)
    .bind(&reservation.source_type)
    .bind(&reservation.source_id)
    .bind(reservation.quantity.to_decimal())
    .bind(reservation.remaining.to_decimal())
    .bind(reservation.status.as_str())
    .bind(reservation.created_at)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn update_reservation(
    tx: &mut sqlx::PgConnection,
    reservation: &StockReservation,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), AppError> {
    let result = sqlx::query(
        "UPDATE stock_reservations SET remaining_qty=$3,status=$4,updated_at=$5 \
         WHERE tenant_id=$1 AND id=$2 AND status='active'",
    )
    .bind(reservation.tenant_id.as_uuid())
    .bind(reservation.id.as_uuid())
    .bind(reservation.remaining.to_decimal())
    .bind(reservation.status.as_str())
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if result.rows_affected() != 1 {
        return Err(AppError::conflict("预占记录已被其他操作修改，请重试"));
    }
    Ok(())
}

async fn insert_event(
    tx: &mut sqlx::PgConnection,
    reservation: &StockReservation,
    operation: &str,
    quantity: Qty4,
    request_key: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO stock_reservation_events \
         (id,tenant_id,reservation_id,operation,qty,remaining_after,request_key,created_at) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(StockReservationEventId::new().as_uuid())
    .bind(reservation.tenant_id.as_uuid())
    .bind(reservation.id.as_uuid())
    .bind(operation)
    .bind(quantity.to_decimal())
    .bind(reservation.remaining.to_decimal())
    .bind(request_key)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

fn read_qty(row: &sqlx::postgres::PgRow, name: &str) -> Result<Qty4, InfraError> {
    Ok(Qty4::from_decimal(row.try_get(name)?)?)
}

fn map_reservation(row: &sqlx::postgres::PgRow) -> Result<StockReservation, InfraError> {
    let status_text: String = row.try_get("status")?;
    let status = ReservationStatus::parse(&status_text)
        .ok_or_else(|| InfraError::message(format!("未知预占状态: {status_text}")))?;
    Ok(StockReservation {
        id: row.try_get::<uuid::Uuid, _>("id")?.into(),
        tenant_id: row.try_get::<uuid::Uuid, _>("tenant_id")?.into(),
        stock_id: row.try_get::<uuid::Uuid, _>("stock_id")?.into(),
        warehouse_id: row.try_get::<uuid::Uuid, _>("warehouse_id")?.into(),
        sku_id: row.try_get::<uuid::Uuid, _>("sku_id")?.into(),
        batch_no: row.try_get("batch_no")?,
        source_type: row.try_get("source_type")?,
        source_id: row.try_get("source_id")?,
        quantity: read_qty(row, "qty")?,
        remaining: read_qty(row, "remaining_qty")?,
        status,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_event(row: &sqlx::postgres::PgRow) -> Result<StockReservationEventDto, InfraError> {
    Ok(StockReservationEventDto {
        id: row.try_get("id")?,
        reservation_id: row.try_get("reservation_id")?,
        operation: row.try_get("operation")?,
        quantity: read_qty(row, "qty")?.to_string(),
        remaining_after: read_qty(row, "remaining_after")?.to_string(),
        request_key: row.try_get("request_key")?,
        created_at: row.try_get("created_at")?,
    })
}
