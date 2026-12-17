use async_trait::async_trait;
use chrono::NaiveDate;
use sqlx::{SqliteConnection, SqlitePool};

use jxc_domain::{
    DomainError, OpeningBalanceId, OpeningBalanceKind, OpeningBalanceLine, OpeningInitialization,
    OpeningInitializationId, OpeningRepository, OpeningStockLine, PartnerId, TenantId, UserId,
};

use crate::{
    error::InfraError,
    sqlite::support::{datetime, decimal, optional_date, optional_text, optional_uuid, text, uuid},
};

pub struct SqliteOpeningRepository {
    pool: SqlitePool,
}

impl SqliteOpeningRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl OpeningRepository for SqliteOpeningRepository {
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
    connection: &mut SqliteConnection,
    tenant_id: TenantId,
) -> Result<Option<OpeningInitialization>, InfraError> {
    let tenant = tenant_id.to_string();
    let Some(header) = sqlx::query(
        "SELECT id, tenant_id, initialization_date, note, created_by, created_at FROM opening_initializations WHERE tenant_id=?1",
    )
    .bind(&tenant)
    .fetch_optional(&mut *connection)
    .await?
    else {
        return Ok(None);
    };
    let initialization_id = text(&header, "id")?;

    let stock_rows = sqlx::query(
        "SELECT id, warehouse_id, product_id, sku_id, batch_no, expire_date, quantity, unit_cost, note FROM opening_stock_lines WHERE tenant_id=?1 AND initialization_id=?2 ORDER BY id",
    )
    .bind(&tenant)
    .bind(&initialization_id)
    .fetch_all(&mut *connection)
    .await?;
    let stock_lines = stock_rows
        .iter()
        .map(|row| {
            Ok(OpeningStockLine {
                id: uuid(row, "id")?,
                warehouse_id: uuid(row, "warehouse_id")?.into(),
                product_id: uuid(row, "product_id")?.into(),
                sku_id: optional_uuid(row, "sku_id")?.map(Into::into),
                batch_no: text(row, "batch_no")?,
                expire_date: optional_date(row, "expire_date")?,
                quantity: decimal(row, "quantity")?,
                unit_cost: decimal(row, "unit_cost")?,
                note: optional_text(row, "note")?,
            })
        })
        .collect::<Result<Vec<_>, InfraError>>()?;

    let balance_rows = sqlx::query(
        "SELECT id, balance_kind, partner_id, amount, note FROM opening_balance_lines WHERE tenant_id=?1 AND initialization_id=?2 ORDER BY id",
    )
    .bind(&tenant)
    .bind(&initialization_id)
    .fetch_all(&mut *connection)
    .await?;
    let balance_lines = balance_rows
        .iter()
        .map(|row| {
            Ok(OpeningBalanceLine {
                id: OpeningBalanceId::from_uuid(uuid(row, "id")?),
                kind: OpeningBalanceKind::parse(&text(row, "balance_kind")?)?,
                partner_id: PartnerId::from_uuid(uuid(row, "partner_id")?),
                amount: decimal(row, "amount")?,
                note: optional_text(row, "note")?,
            })
        })
        .collect::<Result<Vec<_>, DomainError>>()?;

    let initialization_date =
        NaiveDate::parse_from_str(&text(&header, "initialization_date")?, "%Y-%m-%d")
            .map_err(|error| InfraError::message(format!("无效期初日期: {error}")))?;
    Ok(Some(OpeningInitialization {
        id: OpeningInitializationId::from_uuid(uuid(&header, "id")?),
        tenant_id: TenantId::from_uuid(uuid(&header, "tenant_id")?),
        initialization_date,
        note: optional_text(&header, "note")?,
        created_by: UserId::from_uuid(uuid(&header, "created_by")?),
        created_at: datetime(&header, "created_at")?,
        stock_lines,
        balance_lines,
    }))
}
