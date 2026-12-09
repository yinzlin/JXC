#![cfg(feature = "sqlite")]

use std::collections::BTreeSet;

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use jxc_application::{AppError, ExpiryNotificationRepository, ExpiryWebhookConfig};
use jxc_contracts::{ExpiryAlertDto, ExpiryAlertSummaryDto};
use jxc_domain::*;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;

use crate::{error::InfraError, sqlite::support};

const HANDLE_OPERATION: &str = "expiry_alert_handle";
const WEBHOOK_SAVE_OPERATION: &str = "expiry_webhook_config_save";

pub struct SqliteExpiryNotificationRepository {
    pool: SqlitePool,
}

impl SqliteExpiryNotificationRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ExpiryNotificationRepository for SqliteExpiryNotificationRepository {
    async fn scan_expiry_alerts(&self, now: DateTime<Utc>) -> Result<u64, AppError> {
        let tenant_ids = sqlx::query_scalar::<_, String>("SELECT id FROM tenants ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        let today = now.date_naive();
        let now_text = support::timestamp(now);
        let mut event_count = 0_u64;

        for tenant_id in tenant_ids {
            let tenant_uuid = parse_uuid(&tenant_id, "tenant_id")?;
            let mut tx = self
                .pool
                .begin_with("BEGIN IMMEDIATE")
                .await
                .map_err(InfraError::from)?;

            let warning_days = load_warning_days(&mut tx, &tenant_id).await?;
            let cutoff = today + Duration::days(warning_days);
            let cutoff = date_text(cutoff);
            let rows = sqlx::query(
                r#"SELECT s.id AS stock_id,s.warehouse_id,s.sku_id,s.batch_no,
                          s.expire_date,s.qty AS qty_raw,
                          a.id AS alert_id,a.alert_type AS old_alert_type,
                          a.status AS old_status,a.generation AS old_generation
                   FROM stocks s
                   LEFT JOIN expiry_alerts a
                     ON a.tenant_id=s.tenant_id AND a.stock_id=s.id
                   WHERE s.tenant_id=?1 AND s.expire_date IS NOT NULL
                     AND (
                       (s.qty>0 AND s.expire_date<=?2)
                       OR EXISTS (
                         SELECT 1 FROM expiry_alerts active
                         WHERE active.tenant_id=s.tenant_id
                           AND active.stock_id=s.id
                           AND active.status<>'resolved'
                       )
                     )"#,
            )
            .bind(&tenant_id)
            .bind(cutoff)
            .fetch_all(&mut *tx)
            .await
            .map_err(InfraError::from)?;

            for row in &rows {
                let stock_id = support::uuid(row, "stock_id")?;
                let warehouse_id = support::uuid(row, "warehouse_id")?;
                let sku_id = support::uuid(row, "sku_id")?;
                let batch_no = support::text(row, "batch_no")?;
                let expire_date = required_date(row, "expire_date")?;
                let quantity = qty(row, "qty_raw")?;
                let alert_id = support::optional_uuid(row, "alert_id")?;
                let old_alert_type = support::optional_text(row, "old_alert_type")?;
                let old_status = support::optional_text(row, "old_status")?;
                let old_generation: Option<i64> =
                    row.try_get("old_generation").map_err(InfraError::from)?;
                let in_window =
                    quantity.raw() > 0 && expire_date <= today + Duration::days(warning_days);

                if !in_window {
                    if let (Some(alert_id), Some(status)) = (alert_id, old_status)
                        && matches!(status.as_str(), "open" | "handled")
                    {
                        sqlx::query(
                            r#"UPDATE expiry_alerts
                               SET status='resolved',resolved_at=?3,updated_at=?3
                               WHERE tenant_id=?1 AND id=?2
                                 AND status IN ('open','handled')"#,
                        )
                        .bind(&tenant_id)
                        .bind(alert_id.to_string())
                        .bind(&now_text)
                        .execute(&mut *tx)
                        .await
                        .map_err(InfraError::from)?;
                    }
                    continue;
                }

                let next_alert_type = if expire_date < today {
                    "expired"
                } else {
                    "expiring"
                };
                let mut raised: Option<(Uuid, i64)> = None;

                match (alert_id, old_status, old_generation) {
                    (None, None, None) => {
                        let new_alert_id = Uuid::now_v7();
                        let generation = 1_i64;
                        sqlx::query(
                            r#"INSERT INTO expiry_alerts
                               (id,tenant_id,stock_id,warehouse_id,sku_id,batch_no,
                                expire_date,alert_type,status,generation,first_alert_at,
                                last_alert_at,last_seen_qty,created_at,updated_at)
                               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'open',?9,?10,?10,?11,?10,?10)"#,
                        )
                        .bind(new_alert_id.to_string())
                        .bind(&tenant_id)
                        .bind(stock_id.to_string())
                        .bind(warehouse_id.to_string())
                        .bind(sku_id.to_string())
                        .bind(&batch_no)
                        .bind(date_text(expire_date))
                        .bind(next_alert_type)
                        .bind(generation)
                        .bind(&now_text)
                        .bind(quantity.raw())
                        .execute(&mut *tx)
                        .await
                        .map_err(InfraError::from)?;
                        raised = Some((new_alert_id, generation));
                    }
                    (Some(alert_id), Some(old_status), Some(old_generation))
                        if old_status == "resolved" =>
                    {
                        let generation = old_generation.checked_add(1).ok_or_else(|| {
                            InfraError::message("效期预警 generation 超出 i64 范围")
                        })?;
                        reopen_alert(
                            &mut tx,
                            &tenant_id,
                            alert_id,
                            next_alert_type,
                            generation,
                            quantity.raw(),
                            &now_text,
                        )
                        .await?;
                        raised = Some((alert_id, generation));
                    }
                    (Some(alert_id), Some(old_status), Some(old_generation)) => {
                        let became_expired = old_alert_type.as_deref() == Some("expiring")
                            && next_alert_type == "expired";
                        if became_expired {
                            let generation = old_generation.checked_add(1).ok_or_else(|| {
                                InfraError::message("效期预警 generation 超出 i64 范围")
                            })?;
                            reopen_alert(
                                &mut tx,
                                &tenant_id,
                                alert_id,
                                next_alert_type,
                                generation,
                                quantity.raw(),
                                &now_text,
                            )
                            .await?;
                            raised = Some((alert_id, generation));
                        } else {
                            sqlx::query(
                                r#"UPDATE expiry_alerts
                                   SET last_seen_qty=?3,updated_at=?4,
                                       alert_type=?5,expire_date=?6,
                                       warehouse_id=?7,sku_id=?8,batch_no=?9
                                   WHERE tenant_id=?1 AND id=?2"#,
                            )
                            .bind(&tenant_id)
                            .bind(alert_id.to_string())
                            .bind(quantity.raw())
                            .bind(&now_text)
                            .bind(next_alert_type)
                            .bind(date_text(expire_date))
                            .bind(warehouse_id.to_string())
                            .bind(sku_id.to_string())
                            .bind(&batch_no)
                            .execute(&mut *tx)
                            .await
                            .map_err(InfraError::from)?;
                        }
                        debug_assert!(matches!(old_status.as_str(), "open" | "handled"));
                    }
                    _ => {
                        return Err(InfraError::message(
                            "效期预警关联行的 ID、状态或 generation 不完整",
                        )
                        .into());
                    }
                }

                if let Some((alert_id, generation)) = raised {
                    let event = DomainEvent::ExpiryAlertRaised {
                        tenant_id: TenantId::from_uuid(tenant_uuid),
                        alert_id: AlertId::from_uuid(alert_id),
                        stock_id: StockId::from_uuid(stock_id),
                        warehouse_id: WarehouseId::from_uuid(warehouse_id),
                        sku_id: SkuId::from_uuid(sku_id),
                        batch_no: batch_no.clone(),
                        expire_date,
                        alert_type: next_alert_type.to_string(),
                        generation,
                        quantity: quantity.to_string(),
                        occurred_at: now,
                    };
                    insert_outbox(&mut tx, &event).await?;
                    event_count += 1;
                }
            }

            tx.commit().await.map_err(InfraError::from)?;
        }

        Ok(event_count)
    }

    async fn list_alerts(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        warehouse_ids: &BTreeSet<WarehouseId>,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<ExpiryAlertDto>, i64), AppError> {
        if warehouse_ids.is_empty() {
            return Ok((Vec::new(), 0));
        }

        let tenant_id = tenant_id.to_string();
        let user_id = user_id.as_uuid();
        let build_query = |select: &'static str| {
            let mut query = alert_query(select, user_id);
            query
                .push(" WHERE a.tenant_id=")
                .push_bind(tenant_id.clone());
            push_warehouse_scope(&mut query, "a.warehouse_id", warehouse_ids);
            if let Some(status) = status {
                query.push(" AND a.status=").push_bind(status);
            }
            query
        };

        let total = build_query("SELECT COUNT(*)")
            .build_query_scalar::<i64>()
            .fetch_one(&self.pool)
            .await
            .map_err(InfraError::from)?;

        let mut query = build_query(ALERT_SELECT);
        query
            .push(" ORDER BY a.expire_date,a.id LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        let today = Utc::now().date_naive();
        let items = rows
            .iter()
            .map(|row| map_alert(row, today))
            .collect::<Result<Vec<_>, InfraError>>()
            .map_err(AppError::from)?;
        Ok((items, total))
    }

    async fn alert_summary(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        warehouse_ids: &BTreeSet<WarehouseId>,
    ) -> Result<ExpiryAlertSummaryDto, AppError> {
        if warehouse_ids.is_empty() {
            return Ok(ExpiryAlertSummaryDto {
                unread: 0,
                expired_unread: 0,
                expiring_unread: 0,
            });
        }
        let mut query = QueryBuilder::<Sqlite>::new(
            r#"SELECT
                 COALESCE(SUM(CASE WHEN a.alert_type='expired' THEN 1 ELSE 0 END),0)
                   AS expired_unread,
                 COALESCE(SUM(CASE WHEN a.alert_type='expiring' THEN 1 ELSE 0 END),0)
                   AS expiring_unread
               FROM expiry_alerts a
               LEFT JOIN expiry_alert_reads r
                 ON r.tenant_id=a.tenant_id AND r.alert_id=a.id AND r.user_id="#,
        );
        query
            .push_bind(user_id.to_string())
            .push(" WHERE a.tenant_id=")
            .push_bind(tenant_id.to_string())
            .push(" AND a.status='open' AND COALESCE(r.read_generation,0)<a.generation");
        push_warehouse_scope(&mut query, "a.warehouse_id", warehouse_ids);
        let row = query
            .build()
            .fetch_one(&self.pool)
            .await
            .map_err(InfraError::from)?;
        let expired_unread: i64 = row.try_get("expired_unread").map_err(InfraError::from)?;
        let expiring_unread: i64 = row.try_get("expiring_unread").map_err(InfraError::from)?;
        Ok(ExpiryAlertSummaryDto {
            unread: expired_unread + expiring_unread,
            expired_unread,
            expiring_unread,
        })
    }

    async fn mark_read(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        alert_id: Uuid,
        warehouse_ids: &BTreeSet<WarehouseId>,
    ) -> Result<(), AppError> {
        if warehouse_ids.is_empty() {
            return Err(AppError::Forbidden);
        }
        let now = support::timestamp(Utc::now());
        let mut query = QueryBuilder::<Sqlite>::new(
            r#"INSERT INTO expiry_alert_reads
                 (tenant_id,alert_id,user_id,read_generation,read_at)
               SELECT a.tenant_id,a.id,"#,
        );
        query
            .push_bind(user_id.to_string())
            .push(",a.generation,")
            .push_bind(now)
            .push(" FROM expiry_alerts a WHERE a.tenant_id=")
            .push_bind(tenant_id.to_string())
            .push(" AND a.id=")
            .push_bind(alert_id.to_string());
        push_warehouse_scope(&mut query, "a.warehouse_id", warehouse_ids);
        query.push(
            r#" ON CONFLICT (tenant_id,alert_id,user_id) DO UPDATE SET
                  read_generation=MAX(
                      expiry_alert_reads.read_generation,EXCLUDED.read_generation),
                  read_at=EXCLUDED.read_at"#,
        );
        let result = query
            .build()
            .execute(&self.pool)
            .await
            .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(AppError::Forbidden);
        }
        Ok(())
    }

    async fn mark_all_read(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        warehouse_ids: &BTreeSet<WarehouseId>,
    ) -> Result<u64, AppError> {
        if warehouse_ids.is_empty() {
            return Ok(0);
        }
        let now = support::timestamp(Utc::now());
        let mut query = QueryBuilder::<Sqlite>::new(
            r#"INSERT INTO expiry_alert_reads
                 (tenant_id,alert_id,user_id,read_generation,read_at)
               SELECT a.tenant_id,a.id,"#,
        );
        query
            .push_bind(user_id.to_string())
            .push(",a.generation,")
            .push_bind(now)
            .push(" FROM expiry_alerts a WHERE a.tenant_id=")
            .push_bind(tenant_id.to_string())
            .push(" AND a.status='open'");
        push_warehouse_scope(&mut query, "a.warehouse_id", warehouse_ids);
        query.push(
            r#" ON CONFLICT (tenant_id,alert_id,user_id) DO UPDATE SET
                  read_generation=MAX(
                      expiry_alert_reads.read_generation,EXCLUDED.read_generation),
                  read_at=EXCLUDED.read_at"#,
        );
        let result = query
            .build()
            .execute(&self.pool)
            .await
            .map_err(InfraError::from)?;
        Ok(result.rows_affected())
    }

    async fn handle_alert(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        alert_id: Uuid,
        remark: &str,
        idempotency_key: &str,
        warehouse_ids: &BTreeSet<WarehouseId>,
        now: DateTime<Utc>,
    ) -> Result<ExpiryAlertDto, AppError> {
        if warehouse_ids.is_empty() {
            return Err(AppError::Forbidden);
        }
        let tenant_id = tenant_id.to_string();
        let alert_text = alert_id.to_string();
        let user_uuid = user_id.as_uuid();
        let user_text = user_uuid.to_string();
        let now_text = support::timestamp(now);

        if let Some((operation, reference_type, reference_id)) =
            find_idempotency_record(&self.pool, &tenant_id, idempotency_key)
                .await
                .map_err(AppError::from)?
        {
            ensure_same_operation(
                &operation,
                &reference_type,
                &reference_id,
                HANDLE_OPERATION,
                "expiry_alert",
                &alert_text,
            )?;
            return find_alert_dto(
                &self.pool,
                &tenant_id,
                user_uuid,
                &alert_text,
                warehouse_ids,
                now.date_naive(),
            )
            .await
            .map_err(AppError::from)?
            .ok_or(AppError::Forbidden);
        }

        let Some(generation) =
            find_alert_generation(&self.pool, &tenant_id, &alert_text, warehouse_ids)
                .await
                .map_err(AppError::from)?
        else {
            return Err(AppError::Forbidden);
        };

        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let locked = lock_alert(&mut tx, &tenant_id, &alert_text, warehouse_ids)
            .await
            .map_err(AppError::from)?
            .ok_or(AppError::Forbidden)?;
        if locked.0 != generation {
            return Err(AppError::conflict("预警状态已变化，请重试处理"));
        }
        if locked.1 == "resolved" {
            return Err(AppError::conflict("已解决的效期预警不能处理"));
        }

        sqlx::query(
            r#"UPDATE expiry_alerts
               SET status='handled',handled_at=?3,handled_by=?4,
                   handle_remark=?5,updated_at=?3
               WHERE tenant_id=?1 AND id=?2"#,
        )
        .bind(&tenant_id)
        .bind(&alert_text)
        .bind(&now_text)
        .bind(&user_text)
        .bind(remark)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        let detail = serde_json::to_string(&serde_json::json!({
            "remark": remark,
            "generation": generation,
        }))
        .map_err(|error| InfraError::message(error.to_string()))?;
        sqlx::query(
            r#"INSERT INTO audit_logs
                 (id,tenant_id,user_id,action,object_type,object_id,detail,created_at)
               VALUES (?1,?2,?3,'stock.expiry_alert_handled','expiry_alert',?4,?5,?6)"#,
        )
        .bind(Uuid::now_v7().to_string())
        .bind(&tenant_id)
        .bind(&user_text)
        .bind(&alert_text)
        .bind(detail)
        .bind(&now_text)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        insert_idempotency_record(
            &mut tx,
            &tenant_id,
            idempotency_key,
            HANDLE_OPERATION,
            "expiry_alert",
            &alert_text,
            &now_text,
        )
        .await?;

        let dto = find_alert_dto(
            &mut *tx,
            &tenant_id,
            user_uuid,
            &alert_text,
            warehouse_ids,
            now.date_naive(),
        )
        .await
        .map_err(AppError::from)?
        .ok_or(AppError::Forbidden)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(dto)
    }

    async fn webhook_config(
        &self,
        tenant_id: TenantId,
    ) -> Result<Option<ExpiryWebhookConfig>, AppError> {
        load_webhook_config(&self.pool, &tenant_id.to_string())
            .await
            .map_err(AppError::from)
    }

    async fn save_webhook_config(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        enabled: bool,
        endpoint_url: &str,
        signing_secret: Option<&str>,
        idempotency_key: &str,
        now: DateTime<Utc>,
    ) -> Result<ExpiryWebhookConfig, AppError> {
        let tenant_id = tenant_id.to_string();
        let user_id = user_id.to_string();
        let now_text = support::timestamp(now);
        let normalized_secret = signing_secret
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;

        if let Some((operation, reference_type, reference_id)) =
            find_idempotency_record(&mut *tx, &tenant_id, idempotency_key)
                .await
                .map_err(AppError::from)?
        {
            ensure_same_operation(
                &operation,
                &reference_type,
                &reference_id,
                WEBHOOK_SAVE_OPERATION,
                "tenant",
                &tenant_id,
            )?;
            let config = load_webhook_config(&mut *tx, &tenant_id)
                .await?
                .ok_or_else(|| InfraError::message("Webhook 配置在幂等记录后不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(config);
        }

        sqlx::query(
            r#"INSERT INTO expiry_webhook_configs
                 (tenant_id,enabled,endpoint_url,signing_secret,created_at,updated_at,updated_by)
               VALUES (?1,?2,?3,COALESCE(?4,''),?5,?5,?6)
               ON CONFLICT (tenant_id) DO UPDATE SET
                 enabled=EXCLUDED.enabled,
                 endpoint_url=EXCLUDED.endpoint_url,
                 signing_secret=CASE
                   WHEN ?4 IS NOT NULL THEN EXCLUDED.signing_secret
                   ELSE expiry_webhook_configs.signing_secret
                 END,
                 updated_at=?5,
                 updated_by=?6"#,
        )
        .bind(&tenant_id)
        .bind(if enabled { 1_i64 } else { 0_i64 })
        .bind(endpoint_url)
        .bind(normalized_secret)
        .bind(&now_text)
        .bind(&user_id)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        insert_idempotency_record(
            &mut tx,
            &tenant_id,
            idempotency_key,
            WEBHOOK_SAVE_OPERATION,
            "tenant",
            &tenant_id,
            &now_text,
        )
        .await?;
        let config = load_webhook_config(&mut *tx, &tenant_id)
            .await?
            .ok_or_else(|| InfraError::message("Webhook 配置保存后不存在"))?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(config)
    }
}

const ALERT_SELECT: &str = r#"SELECT a.id,a.stock_id,a.warehouse_id,a.sku_id,a.batch_no,a.expire_date,
                  a.alert_type,a.status,a.generation,a.first_alert_at,a.last_alert_at,
                  a.handled_at,a.handled_by,u.display_name AS handled_by_name,
                  a.handle_remark,a.resolved_at,
                  s.qty AS qty_raw,s.reserved_qty AS reserved_raw,
                  r.read_generation,k.sku_code,g.name AS sku_name"#;

async fn load_warning_days(tx: &mut SqliteConnection, tenant_id: &str) -> Result<i64, InfraError> {
    let value: Option<String> = sqlx::query_scalar(
        r#"SELECT value_json FROM system_settings
           WHERE tenant_id=?1 AND setting_key='stock.expiry.warning_days'"#,
    )
    .bind(tenant_id)
    .fetch_optional(&mut *tx)
    .await?;
    let value = value
        .as_deref()
        .map(serde_json::from_str::<serde_json::Value>)
        .transpose()
        .map_err(|error| InfraError::message(format!("效期预警设置不是有效 JSON: {error}")))?;
    let parsed = value.as_ref().and_then(parse_warning_days);
    Ok(parsed.unwrap_or(30).clamp(1, 3650))
}

fn parse_warning_days(value: &serde_json::Value) -> Option<i64> {
    let text = match value {
        serde_json::Value::Number(number) => number.to_string(),
        serde_json::Value::String(text) => text.trim().to_string(),
        _ => return None,
    };
    let decimal = text.parse::<Decimal>().ok()?;
    if decimal.fract() != Decimal::ZERO {
        return None;
    }
    if decimal < Decimal::ONE {
        return Some(1);
    }
    if decimal > Decimal::from(3650_i32) {
        return Some(3650);
    }
    decimal.to_i64()
}

async fn reopen_alert(
    tx: &mut SqliteConnection,
    tenant_id: &str,
    alert_id: Uuid,
    alert_type: &str,
    generation: i64,
    last_seen_qty: i64,
    now: &str,
) -> Result<(), InfraError> {
    sqlx::query(
        r#"UPDATE expiry_alerts
           SET alert_type=?3,status='open',generation=?4,last_seen_qty=?5,
               last_alert_at=?6,updated_at=?6,handled_at=NULL,handled_by=NULL,
               handle_remark=NULL,resolved_at=NULL
           WHERE tenant_id=?1 AND id=?2"#,
    )
    .bind(tenant_id)
    .bind(alert_id.to_string())
    .bind(alert_type)
    .bind(generation)
    .bind(last_seen_qty)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

fn alert_query(select: &'static str, user_id: Uuid) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(select);
    query.push(
        r#" FROM expiry_alerts a
            JOIN stocks s ON s.tenant_id=a.tenant_id AND s.id=a.stock_id
            JOIN skus k ON k.tenant_id=a.tenant_id AND k.id=a.sku_id
            JOIN goods g ON g.tenant_id=k.tenant_id AND g.id=k.goods_id
            LEFT JOIN expiry_alert_reads r
              ON r.tenant_id=a.tenant_id AND r.alert_id=a.id AND r.user_id="#,
    );
    query.push_bind(user_id.to_string());
    query.push(" LEFT JOIN users u ON u.tenant_id=a.tenant_id AND u.id=a.handled_by");
    query
}

fn push_warehouse_scope(
    query: &mut QueryBuilder<Sqlite>,
    column: &'static str,
    warehouse_ids: &BTreeSet<WarehouseId>,
) {
    query.push(format!(" AND {column} IN ("));
    let mut separated = query.separated(", ");
    for warehouse_id in warehouse_ids {
        separated.push_bind(warehouse_id.to_string());
    }
    separated.push_unseparated(")");
}

fn qty(row: &SqliteRow, name: &str) -> Result<Qty4, InfraError> {
    Ok(Qty4::from_raw(row.try_get::<i64, _>(name)?))
}

fn map_alert(row: &SqliteRow, today: NaiveDate) -> Result<ExpiryAlertDto, InfraError> {
    let quantity = qty(row, "qty_raw")?;
    let reserved = qty(row, "reserved_raw")?;
    let generation: i64 = row.try_get("generation")?;
    let read_generation: Option<i64> = row.try_get("read_generation")?;
    let status = support::text(row, "status")?;
    let expire_date = required_date(row, "expire_date")?;
    Ok(ExpiryAlertDto {
        id: support::uuid(row, "id")?,
        stock_id: support::uuid(row, "stock_id")?,
        warehouse_id: support::uuid(row, "warehouse_id")?,
        sku_id: support::uuid(row, "sku_id")?,
        sku_code: support::text(row, "sku_code")?,
        sku_name: support::text(row, "sku_name")?,
        batch_no: support::text(row, "batch_no")?,
        expire_date,
        alert_type: support::text(row, "alert_type")?,
        unread: status == "open" && read_generation.unwrap_or(0) < generation,
        status,
        generation,
        quantity: quantity.to_string(),
        available_quantity: quantity.checked_sub(reserved)?.to_string(),
        days_remaining: (expire_date - today).num_days(),
        first_alert_at: support::datetime(row, "first_alert_at")?,
        last_alert_at: support::datetime(row, "last_alert_at")?,
        handled_at: support::optional_datetime(row, "handled_at")?,
        handled_by: support::optional_uuid(row, "handled_by")?,
        handled_by_name: support::optional_text(row, "handled_by_name")?,
        handle_remark: support::optional_text(row, "handle_remark")?,
        resolved_at: support::optional_datetime(row, "resolved_at")?,
    })
}

async fn find_alert_generation<'e, E>(
    executor: E,
    tenant_id: &str,
    alert_id: &str,
    warehouse_ids: &BTreeSet<WarehouseId>,
) -> Result<Option<i64>, InfraError>
where
    E: sqlx::Executor<'e, Database = Sqlite>,
{
    let mut query =
        QueryBuilder::<Sqlite>::new("SELECT a.generation FROM expiry_alerts a WHERE a.tenant_id=");
    query.push_bind(tenant_id);
    query.push(" AND a.id=").push_bind(alert_id);
    push_warehouse_scope(&mut query, "a.warehouse_id", warehouse_ids);
    query
        .build_query_scalar::<i64>()
        .fetch_optional(executor)
        .await
        .map_err(InfraError::from)
}

async fn lock_alert(
    tx: &mut SqliteConnection,
    tenant_id: &str,
    alert_id: &str,
    warehouse_ids: &BTreeSet<WarehouseId>,
) -> Result<Option<(i64, String)>, InfraError> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT a.generation,a.status FROM expiry_alerts a WHERE a.tenant_id=",
    );
    query.push_bind(tenant_id);
    query.push(" AND a.id=").push_bind(alert_id);
    push_warehouse_scope(&mut query, "a.warehouse_id", warehouse_ids);
    query
        .build_query_as::<(i64, String)>()
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)
}

async fn find_alert_dto<'e, E>(
    executor: E,
    tenant_id: &str,
    user_id: Uuid,
    alert_id: &str,
    warehouse_ids: &BTreeSet<WarehouseId>,
    today: NaiveDate,
) -> Result<Option<ExpiryAlertDto>, InfraError>
where
    E: sqlx::Executor<'e, Database = Sqlite>,
{
    let mut query = alert_query(ALERT_SELECT, user_id);
    query
        .push(" WHERE a.tenant_id=")
        .push_bind(tenant_id)
        .push(" AND a.id=")
        .push_bind(alert_id);
    push_warehouse_scope(&mut query, "a.warehouse_id", warehouse_ids);
    let row = query
        .build()
        .fetch_optional(executor)
        .await
        .map_err(InfraError::from)?;
    row.as_ref().map(|row| map_alert(row, today)).transpose()
}

async fn insert_outbox(tx: &mut SqliteConnection, event: &DomainEvent) -> Result<(), InfraError> {
    let payload =
        serde_json::to_string(event).map_err(|error| InfraError::message(error.to_string()))?;
    sqlx::query(
        r#"INSERT INTO outbox_events (id,tenant_id,event_name,payload)
           VALUES (?1,?2,?3,?4)"#,
    )
    .bind(Uuid::now_v7().to_string())
    .bind(event.tenant_id().to_string())
    .bind(event.event_name())
    .bind(payload)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn find_idempotency_record<'e, E>(
    executor: E,
    tenant_id: &str,
    key: &str,
) -> Result<Option<(String, String, String)>, InfraError>
where
    E: sqlx::Executor<'e, Database = Sqlite>,
{
    sqlx::query_as(
        r#"SELECT operation,reference_type,reference_id FROM idempotency_records
           WHERE tenant_id=?1 AND idempotency_key=?2"#,
    )
    .bind(tenant_id)
    .bind(key)
    .fetch_optional(executor)
    .await
    .map_err(InfraError::from)
}

fn ensure_same_operation(
    operation: &str,
    reference_type: &str,
    reference_id: &str,
    expected_operation: &str,
    expected_reference_type: &str,
    expected_reference_id: &str,
) -> Result<(), AppError> {
    if operation != expected_operation
        || reference_type != expected_reference_type
        || reference_id != expected_reference_id
    {
        return Err(AppError::from(DomainError::conflict(
            "幂等键已被其他操作或对象使用",
        )));
    }
    Ok(())
}

async fn insert_idempotency_record(
    tx: &mut SqliteConnection,
    tenant_id: &str,
    key: &str,
    operation: &str,
    reference_type: &str,
    reference_id: &str,
    now: &str,
) -> Result<(), InfraError> {
    sqlx::query(
        r#"INSERT INTO idempotency_records
             (id,tenant_id,idempotency_key,operation,reference_type,reference_id,created_at)
           VALUES (?1,?2,?3,?4,?5,?6,?7)"#,
    )
    .bind(Uuid::now_v7().to_string())
    .bind(tenant_id)
    .bind(key)
    .bind(operation)
    .bind(reference_type)
    .bind(reference_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn load_webhook_config<'e, E>(
    executor: E,
    tenant_id: &str,
) -> Result<Option<ExpiryWebhookConfig>, InfraError>
where
    E: sqlx::Executor<'e, Database = Sqlite>,
{
    let row = sqlx::query(
        r#"SELECT tenant_id,enabled,endpoint_url,signing_secret,updated_at
           FROM expiry_webhook_configs WHERE tenant_id=?1"#,
    )
    .bind(tenant_id)
    .fetch_optional(executor)
    .await?;
    row.as_ref()
        .map(|row| {
            Ok(ExpiryWebhookConfig {
                tenant_id: TenantId::from_uuid(support::uuid(row, "tenant_id")?),
                enabled: support::boolean(row, "enabled")?,
                endpoint_url: support::text(row, "endpoint_url")?,
                signing_secret: support::text(row, "signing_secret")?,
                updated_at: support::datetime(row, "updated_at")?,
            })
        })
        .transpose()
}

fn required_date(row: &SqliteRow, name: &str) -> Result<NaiveDate, InfraError> {
    support::optional_date(row, name)?
        .ok_or_else(|| InfraError::message(format!("效期字段 {name} 不能为空")))
}

fn date_text(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

fn parse_uuid(value: &str, name: &str) -> Result<Uuid, InfraError> {
    Uuid::parse_str(value)
        .map_err(|error| InfraError::message(format!("无效 UUID 字段 {name}: {error}")))
}
