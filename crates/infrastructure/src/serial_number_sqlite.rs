#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use sqlx::SqlitePool;

use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteSerialNumberRepository {
    pool: SqlitePool,
}

impl SqliteSerialNumberRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

fn map_serial(row: &sqlx::sqlite::SqliteRow) -> Result<SerialNumber, InfraError> {
    let status = support::text(row, "status")?;
    let status =
        SerialNumberStatus::parse(&status).ok_or_else(|| InfraError::message("无效序列号状态"))?;
    Ok(SerialNumber {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        sku_id: support::uuid(row, "sku_id")?.into(),
        warehouse_id: support::uuid(row, "warehouse_id")?.into(),
        serial_no: support::text(row, "serial_no")?,
        cost_layer_id: support::optional_uuid(row, "cost_layer_id")?.map(Into::into),
        status,
        reference_type: support::optional_text(row, "reference_type")?,
        reference_id: support::optional_text(row, "reference_id")?,
        remark: support::optional_text(row, "remark")?,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

#[async_trait]
impl SerialNumberRepository for SqliteSerialNumberRepository {
    async fn create_many(&self, serials: &[SerialNumber]) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        for serial in serials {
            sqlx::query(
                "INSERT INTO serial_number \
                 (id,tenant_id,sku_id,warehouse_id,serial_no,cost_layer_id,status, \
                  reference_type,reference_id,remark,created_at,updated_at) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            )
            .bind(serial.id.as_uuid().to_string())
            .bind(serial.tenant_id.as_uuid().to_string())
            .bind(serial.sku_id.as_uuid().to_string())
            .bind(serial.warehouse_id.as_uuid().to_string())
            .bind(&serial.serial_no)
            .bind(serial.cost_layer_id.map(|id| id.as_uuid().to_string()))
            .bind(serial.status.as_str())
            .bind(&serial.reference_type)
            .bind(&serial.reference_id)
            .bind(&serial.remark)
            .bind(support::timestamp(serial.created_at))
            .bind(support::timestamp(serial.updated_at))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: SerialNumberId,
    ) -> Result<Option<SerialNumber>, DomainError> {
        let row = sqlx::query(
            "SELECT id,tenant_id,sku_id,warehouse_id,serial_no,cost_layer_id,status, \
             reference_type,reference_id,remark,created_at,updated_at \
             FROM serial_number WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(id.as_uuid().to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(|row| map_serial(&row))
            .transpose()
            .map_err(Into::into)
    }

    async fn find_by_no(
        &self,
        tenant_id: TenantId,
        serial_no: &str,
    ) -> Result<Option<SerialNumber>, DomainError> {
        let row = sqlx::query(
            "SELECT id,tenant_id,sku_id,warehouse_id,serial_no,cost_layer_id,status, \
             reference_type,reference_id,remark,created_at,updated_at \
             FROM serial_number WHERE tenant_id=?1 AND serial_no=?2",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(serial_no)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(|row| map_serial(&row))
            .transpose()
            .map_err(Into::into)
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        sku_id: Option<SkuId>,
        warehouse_id: Option<WarehouseId>,
        status: Option<SerialNumberStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<SerialNumber>, DomainError> {
        let sku_id = sku_id.map(|id| id.as_uuid().to_string());
        let warehouse_id = warehouse_id.map(|id| id.as_uuid().to_string());
        let status = status.map(|value| value.as_str().to_string());
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM serial_number WHERE tenant_id=?1 \
             AND (?2 IS NULL OR sku_id=?2) AND (?3 IS NULL OR warehouse_id=?3) \
             AND (?4 IS NULL OR status=?4)",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(&sku_id)
        .bind(&warehouse_id)
        .bind(&status)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows = sqlx::query(
            "SELECT id,tenant_id,sku_id,warehouse_id,serial_no,cost_layer_id,status, \
             reference_type,reference_id,remark,created_at,updated_at \
             FROM serial_number WHERE tenant_id=?1 AND (?2 IS NULL OR sku_id=?2) \
             AND (?3 IS NULL OR warehouse_id=?3) AND (?4 IS NULL OR status=?4) \
             ORDER BY created_at DESC, serial_no LIMIT ?5 OFFSET ?6",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(&sku_id)
        .bind(&warehouse_id)
        .bind(&status)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(Page {
            items: rows.iter().map(map_serial).collect::<Result<_, _>>()?,
            total,
        })
    }

    async fn update(&self, serial: &SerialNumber) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE serial_number SET status=?3,reference_type=?4,reference_id=?5, \
             remark=?6,updated_at=?7 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(serial.tenant_id.as_uuid().to_string())
        .bind(serial.id.as_uuid().to_string())
        .bind(serial.status.as_str())
        .bind(&serial.reference_type)
        .bind(&serial.reference_id)
        .bind(&serial.remark)
        .bind(support::timestamp(serial.updated_at))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }
}
