use async_trait::async_trait;
use chrono::Utc;
use sqlx::{AssertSqlSafe, Row, SqlitePool};

use jxc_application::{AppError, ScaleWritePort};
use jxc_domain::{
    DomainError, MasterDataAuditOperation, MasterDataAuditTargetType, ProductId, ProductScaleCode,
    ProductScaleCodeId, ScaleDevice, ScaleDeviceId, ScaleRepository, ScaleRule, ScaleValueKind,
    TenantId, UserId, WarehouseId,
};

use crate::{
    error::{InfraError, database_to_domain},
    master_data_audit_sqlite::append_snapshot_audit,
    sqlite::{
        support::{boolean, datetime, integer, text, timestamp, uuid},
        write::{begin_immediate, reserve_idempotency},
    },
};

const DEVICE_COLUMNS: &str = "id, tenant_id, warehouse_id, code, name, barcode_prefix, plu_length, value_kind, value_digits, value_decimal_places, check_digit, active, created_at, updated_at";
const SCALE_CODE_COLUMNS: &str =
    "id, tenant_id, scale_device_id, product_id, sku_id, plu, active, created_at, updated_at";

fn map_device(row: &sqlx::sqlite::SqliteRow) -> Result<ScaleDevice, InfraError> {
    let warehouse_id = match row
        .try_get::<Option<String>, _>("warehouse_id")
        .map_err(InfraError::from)?
    {
        Some(value) => Some(WarehouseId::from(uuid_from_str(&value)?)),
        None => None,
    };
    Ok(ScaleDevice {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        warehouse_id,
        code: text(row, "code")?,
        name: text(row, "name")?,
        rule: ScaleRule {
            prefix: text(row, "barcode_prefix")?,
            plu_length: u8::try_from(integer(row, "plu_length")?)
                .map_err(|_| InfraError::message("PLU 位数超出范围"))?,
            value_kind: ScaleValueKind::parse(&text(row, "value_kind")?)
                .map_err(|error| InfraError::message(error.to_string()))?,
            value_digits: u8::try_from(integer(row, "value_digits")?)
                .map_err(|_| InfraError::message("数值位数超出范围"))?,
            value_decimal_places: u8::try_from(integer(row, "value_decimal_places")?)
                .map_err(|_| InfraError::message("小数位超出范围"))?,
            check_digit: boolean(row, "check_digit")?,
        },
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_scale_code(row: &sqlx::sqlite::SqliteRow) -> Result<ProductScaleCode, InfraError> {
    Ok(ProductScaleCode {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        scale_device_id: uuid(row, "scale_device_id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        sku_id: crate::sqlite::support::optional_uuid(row, "sku_id")?.map(Into::into),
        plu: text(row, "plu")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn uuid_from_str(value: &str) -> Result<uuid::Uuid, InfraError> {
    value
        .parse()
        .map_err(|error| InfraError::message(format!("无效 UUID：{error}")))
}

pub struct SqliteScaleStore {
    pool: SqlitePool,
}

impl SqliteScaleStore {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

async fn load_device(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    id: ScaleDeviceId,
) -> Result<Option<ScaleDevice>, AppError> {
    let row = sqlx::query(AssertSqlSafe(format!(
        "SELECT {DEVICE_COLUMNS} FROM scale_devices WHERE tenant_id=?1 AND id=?2"
    )))
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(tx)
    .await
    .map_err(InfraError::from)?;
    row.as_ref()
        .map(|row| map_device(row).map_err(AppError::from))
        .transpose()
}

async fn load_scale_code(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    id: ProductScaleCodeId,
) -> Result<Option<ProductScaleCode>, AppError> {
    let row = sqlx::query(AssertSqlSafe(format!(
        "SELECT {SCALE_CODE_COLUMNS} FROM product_scale_codes WHERE tenant_id=?1 AND id=?2"
    )))
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(tx)
    .await
    .map_err(InfraError::from)?;
    row.as_ref()
        .map(|row| map_scale_code(row).map_err(AppError::from))
        .transpose()
}

#[async_trait]
impl ScaleRepository for SqliteScaleStore {
    async fn devices(&self, tenant_id: TenantId) -> Result<Vec<ScaleDevice>, DomainError> {
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT {DEVICE_COLUMNS} FROM scale_devices WHERE tenant_id=?1 ORDER BY code, id"
        )))
        .bind(tenant_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        rows.iter()
            .map(|row| map_device(row).map_err(DomainError::from))
            .collect()
    }

    async fn device(
        &self,
        tenant_id: TenantId,
        id: ScaleDeviceId,
    ) -> Result<Option<ScaleDevice>, DomainError> {
        let row = sqlx::query(AssertSqlSafe(format!(
            "SELECT {DEVICE_COLUMNS} FROM scale_devices WHERE tenant_id=?1 AND id=?2"
        )))
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref()
            .map(|row| map_device(row).map_err(DomainError::from))
            .transpose()
    }

    async fn device_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<ScaleDevice>, DomainError> {
        let row = sqlx::query(AssertSqlSafe(format!(
            "SELECT {DEVICE_COLUMNS} FROM scale_devices WHERE tenant_id=?1 AND code=?2"
        )))
        .bind(tenant_id.to_string())
        .bind(code)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref()
            .map(|row| map_device(row).map_err(DomainError::from))
            .transpose()
    }

    async fn product_scale_codes(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Vec<ProductScaleCode>, DomainError> {
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT {SCALE_CODE_COLUMNS} FROM product_scale_codes WHERE tenant_id=?1 AND product_id=?2 ORDER BY scale_device_id, plu"
        )))
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        rows.iter()
            .map(|row| map_scale_code(row).map_err(DomainError::from))
            .collect()
    }

    async fn product_scale_code(
        &self,
        tenant_id: TenantId,
        id: ProductScaleCodeId,
    ) -> Result<Option<ProductScaleCode>, DomainError> {
        let row = sqlx::query(AssertSqlSafe(format!(
            "SELECT {SCALE_CODE_COLUMNS} FROM product_scale_codes WHERE tenant_id=?1 AND id=?2"
        )))
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref()
            .map(|row| map_scale_code(row).map_err(DomainError::from))
            .transpose()
    }

    async fn scale_code_by_plu(
        &self,
        tenant_id: TenantId,
        scale_device_id: ScaleDeviceId,
        plu: &str,
    ) -> Result<Option<ProductScaleCode>, DomainError> {
        let row = sqlx::query(AssertSqlSafe(format!(
            "SELECT {SCALE_CODE_COLUMNS} FROM product_scale_codes WHERE tenant_id=?1 AND scale_device_id=?2 AND plu=?3"
        )))
        .bind(tenant_id.to_string())
        .bind(scale_device_id.to_string())
        .bind(plu)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref()
            .map(|row| map_scale_code(row).map_err(DomainError::from))
            .transpose()
    }
}

#[async_trait]
impl ScaleWritePort for SqliteScaleStore {
    async fn create_device(
        &self,
        device: &ScaleDevice,
        key: &str,
    ) -> Result<ScaleDevice, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            device.tenant_id,
            key,
            "scale_device.create",
            "scale_device",
            &device.id.to_string(),
        )
        .await?;
        if !inserted {
            let existing = load_device(&mut tx, device.tenant_id, device.id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他电子秤设备创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        sqlx::query(
            "INSERT INTO scale_devices (id, tenant_id, warehouse_id, code, name, barcode_prefix, plu_length, value_kind, value_digits, value_decimal_places, check_digit, active, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        )
        .bind(device.id.to_string())
        .bind(device.tenant_id.to_string())
        .bind(device.warehouse_id.map(|id| id.to_string()))
        .bind(&device.code)
        .bind(&device.name)
        .bind(&device.rule.prefix)
        .bind(i64::from(device.rule.plu_length))
        .bind(device.rule.value_kind.as_str())
        .bind(i64::from(device.rule.value_digits))
        .bind(i64::from(device.rule.value_decimal_places))
        .bind(i64::from(device.rule.check_digit))
        .bind(i64::from(device.active))
        .bind(timestamp(device.created_at))
        .bind(timestamp(device.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(device.clone())
    }

    async fn update_device(
        &self,
        device: &ScaleDevice,
        key: &str,
    ) -> Result<ScaleDevice, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            device.tenant_id,
            key,
            "scale_device.update",
            "scale_device",
            &device.id.to_string(),
        )
        .await?;
        if !inserted {
            let existing = load_device(&mut tx, device.tenant_id, device.id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他电子秤设备更新请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        let result = sqlx::query(
            "UPDATE scale_devices SET warehouse_id=?3, code=?4, name=?5, barcode_prefix=?6, plu_length=?7, value_kind=?8, value_digits=?9, value_decimal_places=?10, check_digit=?11, active=?12, updated_at=?13 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(device.tenant_id.to_string())
        .bind(device.id.to_string())
        .bind(device.warehouse_id.map(|id| id.to_string()))
        .bind(&device.code)
        .bind(&device.name)
        .bind(&device.rule.prefix)
        .bind(i64::from(device.rule.plu_length))
        .bind(device.rule.value_kind.as_str())
        .bind(i64::from(device.rule.value_digits))
        .bind(i64::from(device.rule.value_decimal_places))
        .bind(i64::from(device.rule.check_digit))
        .bind(i64::from(device.active))
        .bind(timestamp(device.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("电子秤设备不存在").into());
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(device.clone())
    }

    async fn delete_device(
        &self,
        tenant_id: TenantId,
        device_id: ScaleDeviceId,
        key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "scale_device.delete",
            "scale_device",
            &device_id.to_string(),
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        let result = sqlx::query("DELETE FROM scale_devices WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(device_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("电子秤设备不存在").into());
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn create_product_scale_code(
        &self,
        code: &ProductScaleCode,
        actor: UserId,
        key: &str,
    ) -> Result<ProductScaleCode, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            code.tenant_id,
            key,
            "product_scale_code.create",
            "product_scale_code",
            &code.id.to_string(),
        )
        .await?;
        if !inserted {
            let existing = load_scale_code(&mut tx, code.tenant_id, code.id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他 PLU 创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        sqlx::query(
            "INSERT INTO product_scale_codes (id, tenant_id, scale_device_id, product_id, plu, active, created_at, updated_at, sku_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,(SELECT b.sku_id FROM product_sku_bindings b WHERE b.tenant_id=?2 AND b.product_id=?4))",
        )
        .bind(code.id.to_string())
        .bind(code.tenant_id.to_string())
        .bind(code.scale_device_id.to_string())
        .bind(code.product_id.to_string())
        .bind(&code.plu)
        .bind(i64::from(code.active))
        .bind(timestamp(code.created_at))
        .bind(timestamp(code.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let saved = load_scale_code(&mut *tx, code.tenant_id, code.id)
            .await?
            .ok_or_else(|| AppError::conflict("电子秤 PLU 写入后无法读取"))?;
        append_snapshot_audit(
            &mut tx,
            None,
            Some(&saved),
            code.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::ProductScaleCode,
            code.id.as_uuid(),
            key,
            code.created_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn update_product_scale_code(
        &self,
        code: &ProductScaleCode,
        actor: UserId,
        key: &str,
    ) -> Result<ProductScaleCode, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            code.tenant_id,
            key,
            "product_scale_code.update",
            "product_scale_code",
            &code.id.to_string(),
        )
        .await?;
        if !inserted {
            let existing = load_scale_code(&mut tx, code.tenant_id, code.id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他 PLU 更新请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        let previous = load_scale_code(&mut tx, code.tenant_id, code.id)
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤 PLU 不存在"))?;
        let result = sqlx::query(
            "UPDATE product_scale_codes SET plu=?3, active=?4, updated_at=?5 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(code.tenant_id.to_string())
        .bind(code.id.to_string())
        .bind(&code.plu)
        .bind(i64::from(code.active))
        .bind(timestamp(Utc::now()))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("电子秤 PLU 不存在").into());
        }
        let saved = load_scale_code(&mut tx, code.tenant_id, code.id)
            .await?
            .unwrap_or_else(|| code.clone());
        append_snapshot_audit(
            &mut tx,
            Some(&previous),
            Some(&saved),
            code.tenant_id,
            actor,
            if previous.active && !saved.active {
                MasterDataAuditOperation::Deactivate
            } else if !previous.active && saved.active {
                MasterDataAuditOperation::Activate
            } else {
                MasterDataAuditOperation::Update
            },
            MasterDataAuditTargetType::ProductScaleCode,
            code.id.as_uuid(),
            key,
            saved.updated_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn delete_product_scale_code(
        &self,
        tenant_id: TenantId,
        code_id: ProductScaleCodeId,
        actor: UserId,
        key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "product_scale_code.delete",
            "product_scale_code",
            &code_id.to_string(),
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        let previous = load_scale_code(&mut tx, tenant_id, code_id)
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤 PLU 不存在"))?;
        let result = sqlx::query("DELETE FROM product_scale_codes WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(code_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("电子秤 PLU 不存在").into());
        }
        append_snapshot_audit(
            &mut tx,
            Some(&previous),
            None,
            tenant_id,
            actor,
            MasterDataAuditOperation::Delete,
            MasterDataAuditTargetType::ProductScaleCode,
            code_id.as_uuid(),
            key,
            Utc::now(),
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }
}
