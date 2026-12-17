use async_trait::async_trait;
use chrono::{DateTime, NaiveDate};
use rust_decimal::Decimal;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use jxc_domain::{
    DomainError, OpeningBalanceId, OpeningBalanceKind, OpeningBalanceLine, OpeningInitialization,
    OpeningInitializationId, OpeningRepository, OpeningStockLine, PartnerId, TenantId, UserId,
};

use crate::error::InfraError;

#[derive(Debug, FromRow)]
struct OpeningInitializationRow {
    id: Uuid,
    tenant_id: Uuid,
    initialization_date: NaiveDate,
    note: Option<String>,
    created_by: Uuid,
    created_at: DateTime<chrono::Utc>,
}

#[derive(Debug, FromRow)]
struct OpeningStockLineRow {
    id: Uuid,
    warehouse_id: Uuid,
    product_id: Uuid,
    sku_id: Option<Uuid>,
    batch_no: String,
    expire_date: Option<NaiveDate>,
    quantity: Decimal,
    unit_cost: Decimal,
    note: Option<String>,
}

#[derive(Debug, FromRow)]
struct OpeningBalanceLineRow {
    id: Uuid,
    balance_kind: String,
    partner_id: Uuid,
    amount: Decimal,
    note: Option<String>,
}

pub struct PgOpeningRepository {
    pool: PgPool,
}

impl PgOpeningRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl OpeningRepository for PgOpeningRepository {
    async fn latest(
        &self,
        tenant_id: TenantId,
    ) -> Result<Option<OpeningInitialization>, DomainError> {
        let mut connection = self.pool.acquire().await.map_err(InfraError::from)?;
        load_latest(&mut connection, tenant_id)
            .await
            .map_err(DomainError::from)
    }
}

pub(crate) async fn load_latest(
    connection: &mut PgConnection,
    tenant_id: TenantId,
) -> Result<Option<OpeningInitialization>, InfraError> {
    let Some(header) = sqlx::query_as::<_, OpeningInitializationRow>(
        "SELECT id, tenant_id, initialization_date, note, created_by, created_at FROM opening_initializations WHERE tenant_id=$1",
    )
    .bind(tenant_id.as_uuid())
    .fetch_optional(&mut *connection)
    .await?
    else {
        return Ok(None);
    };

    let stock_lines = sqlx::query_as::<_, OpeningStockLineRow>(
        "SELECT id, warehouse_id, product_id, sku_id, batch_no, expire_date, quantity, unit_cost, note FROM opening_stock_lines WHERE tenant_id=$1 AND initialization_id=$2 ORDER BY id",
    )
    .bind(tenant_id.as_uuid())
    .bind(header.id)
    .fetch_all(&mut *connection)
    .await?
    .into_iter()
    .map(|row| OpeningStockLine {
        id: row.id,
        warehouse_id: row.warehouse_id.into(),
        product_id: row.product_id.into(),
        sku_id: row.sku_id.map(Into::into),
        batch_no: row.batch_no,
        expire_date: row.expire_date,
        quantity: row.quantity,
        unit_cost: row.unit_cost,
        note: row.note,
    })
    .collect();

    let balance_lines = sqlx::query_as::<_, OpeningBalanceLineRow>(
        "SELECT id, balance_kind, partner_id, amount, note FROM opening_balance_lines WHERE tenant_id=$1 AND initialization_id=$2 ORDER BY id",
    )
    .bind(tenant_id.as_uuid())
    .bind(header.id)
    .fetch_all(&mut *connection)
    .await?
    .into_iter()
    .map(|row| {
        Ok(OpeningBalanceLine {
            id: OpeningBalanceId::from_uuid(row.id),
            kind: OpeningBalanceKind::parse(&row.balance_kind)?,
            partner_id: PartnerId::from_uuid(row.partner_id),
            amount: row.amount,
            note: row.note,
        })
    })
    .collect::<Result<Vec<_>, DomainError>>()?;

    Ok(Some(OpeningInitialization {
        id: OpeningInitializationId::from_uuid(header.id),
        tenant_id: TenantId::from_uuid(header.tenant_id),
        initialization_date: header.initialization_date,
        note: header.note,
        created_by: UserId::from_uuid(header.created_by),
        created_at: header.created_at,
        stock_lines,
        balance_lines,
    }))
}
