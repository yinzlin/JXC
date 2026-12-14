use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{AssertSqlSafe, FromRow, PgPool};
use uuid::Uuid;

use jxc_application::{AppError, ScaleWritePort};
use jxc_domain::{
    DomainError, MasterDataAuditOperation, MasterDataAuditTargetType, ProductId, ProductScaleCode,
    ProductScaleCodeId, ScaleDevice, ScaleDeviceId, ScaleRepository, ScaleRule, ScaleValueKind,
    TenantId, UserId, WarehouseId,
};

use crate::{
    error::{InfraError, database_to_domain},
    master_data_audit_pg::append_snapshot_audit,
    write::reserve_idempotency,
};

#[derive(Debug, FromRow)]
struct ScaleDeviceRow {
    id: Uuid,
    tenant_id: Uuid,
    warehouse_id: Option<Uuid>,
    code: String,
    name: String,
    barcode_prefix: String,
    plu_length: i32,
    value_kind: String,
    value_digits: i32,
    value_decimal_places: i32,
    check_digit: bool,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<ScaleDeviceRow> for ScaleDevice {
    type Error = InfraError;

    fn try_from(row: ScaleDeviceRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            warehouse_id: row.warehouse_id.map(WarehouseId::from),
            code: row.code,
            name: row.name,
            rule: ScaleRule {
                prefix: row.barcode_prefix,
                plu_length: u8::try_from(row.plu_length)
                    .map_err(|_| InfraError::message("PLU 位数超出范围"))?,
                value_kind: ScaleValueKind::parse(&row.value_kind)
                    .map_err(|error| InfraError::message(error.to_string()))?,
                value_digits: u8::try_from(row.value_digits)
                    .map_err(|_| InfraError::message("数值位数超出范围"))?,
                value_decimal_places: u8::try_from(row.value_decimal_places)
                    .map_err(|_| InfraError::message("小数位超出范围"))?,
                check_digit: row.check_digit,
            },
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[derive(Debug, FromRow)]
struct ProductScaleCodeRow {
    id: Uuid,
    tenant_id: Uuid,
    scale_device_id: Uuid,
    product_id: Uuid,
    sku_id: Option<Uuid>,
    plu: String,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<ProductScaleCodeRow> for ProductScaleCode {
    fn from(row: ProductScaleCodeRow) -> Self {
        Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            scale_device_id: row.scale_device_id.into(),
            product_id: row.product_id.into(),
            sku_id: row.sku_id.map(Into::into),
            plu: row.plu,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

pub struct PgScaleStore {
    pool: PgPool,
}

impl PgScaleStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

const DEVICE_COLUMNS: &str = "id, tenant_id, warehouse_id, code, name, barcode_prefix, plu_length, value_kind, value_digits, value_decimal_places, check_digit, active, created_at, updated_at";
const SCALE_CODE_COLUMNS: &str =
    "id, tenant_id, scale_device_id, product_id, sku_id, plu, active, created_at, updated_at";

async fn load_device(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    id: ScaleDeviceId,
) -> Result<Option<ScaleDevice>, AppError> {
    let row = sqlx::query_as::<_, ScaleDeviceRow>(AssertSqlSafe(format!(
        "SELECT {DEVICE_COLUMNS} FROM scale_devices WHERE tenant_id=$1 AND id=$2"
    )))
    .bind(tenant_id.as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx)
    .await
    .map_err(InfraError::from)?;
    row.map(|row| row.try_into().map_err(AppError::from))
        .transpose()
}

async fn load_scale_code(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    id: ProductScaleCodeId,
) -> Result<Option<ProductScaleCode>, AppError> {
    let row = sqlx::query_as::<_, ProductScaleCodeRow>(AssertSqlSafe(format!(
        "SELECT {SCALE_CODE_COLUMNS} FROM product_scale_codes WHERE tenant_id=$1 AND id=$2"
    )))
    .bind(tenant_id.as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx)
    .await
    .map_err(InfraError::from)?;
    Ok(row.map(Into::into))
}

#[async_trait]
impl ScaleRepository for PgScaleStore {
    async fn devices(&self, tenant_id: TenantId) -> Result<Vec<ScaleDevice>, DomainError> {
        let rows = sqlx::query_as::<_, ScaleDeviceRow>(AssertSqlSafe(format!(
            "SELECT {DEVICE_COLUMNS} FROM scale_devices WHERE tenant_id=$1 ORDER BY code, id"
        )))
        .bind(tenant_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        rows.into_iter()
            .map(|row| row.try_into().map_err(DomainError::from))
            .collect()
    }

    async fn device(
        &self,
        tenant_id: TenantId,
        id: ScaleDeviceId,
    ) -> Result<Option<ScaleDevice>, DomainError> {
        sqlx::query_as::<_, ScaleDeviceRow>(AssertSqlSafe(format!(
            "SELECT {DEVICE_COLUMNS} FROM scale_devices WHERE tenant_id=$1 AND id=$2"
        )))
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?
        .map(|row| row.try_into().map_err(DomainError::from))
        .transpose()
    }

    async fn device_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<ScaleDevice>, DomainError> {
        sqlx::query_as::<_, ScaleDeviceRow>(AssertSqlSafe(format!(
            "SELECT {DEVICE_COLUMNS} FROM scale_devices WHERE tenant_id=$1 AND code=$2"
        )))
        .bind(tenant_id.as_uuid())
        .bind(code)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?
        .map(|row| row.try_into().map_err(DomainError::from))
        .transpose()
    }

    async fn product_scale_codes(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Vec<ProductScaleCode>, DomainError> {
        let rows = sqlx::query_as::<_, ProductScaleCodeRow>(AssertSqlSafe(format!(
            "SELECT {SCALE_CODE_COLUMNS} FROM product_scale_codes WHERE tenant_id=$1 AND product_id=$2 ORDER BY scale_device_id, plu"
        )))
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn product_scale_code(
        &self,
        tenant_id: TenantId,
        id: ProductScaleCodeId,
    ) -> Result<Option<ProductScaleCode>, DomainError> {
        let row = sqlx::query_as::<_, ProductScaleCodeRow>(AssertSqlSafe(format!(
            "SELECT {SCALE_CODE_COLUMNS} FROM product_scale_codes WHERE tenant_id=$1 AND id=$2"
        )))
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(row.map(Into::into))
    }

    async fn scale_code_by_plu(
        &self,
        tenant_id: TenantId,
        scale_device_id: ScaleDeviceId,
        plu: &str,
    ) -> Result<Option<ProductScaleCode>, DomainError> {
        let row = sqlx::query_as::<_, ProductScaleCodeRow>(AssertSqlSafe(format!(
            "SELECT {SCALE_CODE_COLUMNS} FROM product_scale_codes WHERE tenant_id=$1 AND scale_device_id=$2 AND plu=$3"
        )))
        .bind(tenant_id.as_uuid())
        .bind(scale_device_id.as_uuid())
        .bind(plu)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(row.map(Into::into))
    }
}

#[async_trait]
impl ScaleWritePort for PgScaleStore {
    async fn create_device(
        &self,
        device: &ScaleDevice,
        key: &str,
    ) -> Result<ScaleDevice, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            "INSERT INTO scale_devices (id, tenant_id, warehouse_id, code, name, barcode_prefix, plu_length, value_kind, value_digits, value_decimal_places, check_digit, active, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
        )
        .bind(device.id.as_uuid())
        .bind(device.tenant_id.as_uuid())
        .bind(device.warehouse_id.map(|id| id.as_uuid()))
        .bind(&device.code)
        .bind(&device.name)
        .bind(&device.rule.prefix)
        .bind(i32::from(device.rule.plu_length))
        .bind(device.rule.value_kind.as_str())
        .bind(i32::from(device.rule.value_digits))
        .bind(i32::from(device.rule.value_decimal_places))
        .bind(device.rule.check_digit)
        .bind(device.active)
        .bind(device.created_at)
        .bind(device.updated_at)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            "UPDATE scale_devices SET warehouse_id=$3, code=$4, name=$5, barcode_prefix=$6, plu_length=$7, value_kind=$8, value_digits=$9, value_decimal_places=$10, check_digit=$11, active=$12, updated_at=$13 WHERE tenant_id=$1 AND id=$2",
        )
        .bind(device.tenant_id.as_uuid())
        .bind(device.id.as_uuid())
        .bind(device.warehouse_id.map(|id| id.as_uuid()))
        .bind(&device.code)
        .bind(&device.name)
        .bind(&device.rule.prefix)
        .bind(i32::from(device.rule.plu_length))
        .bind(device.rule.value_kind.as_str())
        .bind(i32::from(device.rule.value_digits))
        .bind(i32::from(device.rule.value_decimal_places))
        .bind(device.rule.check_digit)
        .bind(device.active)
        .bind(device.updated_at)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
        let result = sqlx::query("DELETE FROM scale_devices WHERE tenant_id=$1 AND id=$2")
            .bind(tenant_id.as_uuid())
            .bind(device_id.as_uuid())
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            "INSERT INTO product_scale_codes (id, tenant_id, scale_device_id, product_id, plu, active, created_at, updated_at, sku_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,(SELECT b.sku_id FROM product_sku_bindings b WHERE b.tenant_id=$2 AND b.product_id=$4))",
        )
        .bind(code.id.as_uuid())
        .bind(code.tenant_id.as_uuid())
        .bind(code.scale_device_id.as_uuid())
        .bind(code.product_id.as_uuid())
        .bind(&code.plu)
        .bind(code.active)
        .bind(code.created_at)
        .bind(code.updated_at)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            "UPDATE product_scale_codes SET plu=$3, active=$4, updated_at=$5 WHERE tenant_id=$1 AND id=$2",
        )
        .bind(code.tenant_id.as_uuid())
        .bind(code.id.as_uuid())
        .bind(&code.plu)
        .bind(code.active)
        .bind(code.updated_at)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("电子秤 PLU 不存在").into());
        }
        let saved = load_scale_code(&mut tx, code.tenant_id, code.id)
            .await?
            .ok_or_else(|| AppError::conflict("电子秤 PLU 更新后无法读取"))?;
        let operation = if previous.active && !saved.active {
            MasterDataAuditOperation::Deactivate
        } else if !previous.active && saved.active {
            MasterDataAuditOperation::Activate
        } else {
            MasterDataAuditOperation::Update
        };
        append_snapshot_audit(
            &mut tx,
            Some(&previous),
            Some(&saved),
            code.tenant_id,
            actor,
            operation,
            MasterDataAuditTargetType::ProductScaleCode,
            code.id.as_uuid(),
            key,
            code.updated_at,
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
        let result = sqlx::query("DELETE FROM product_scale_codes WHERE tenant_id=$1 AND id=$2")
            .bind(tenant_id.as_uuid())
            .bind(code_id.as_uuid())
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
