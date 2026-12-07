#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use sqlx::{Row, SqlitePool};

use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteGoodsRepository {
    pool: SqlitePool,
}

impl SqliteGoodsRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl GoodsRepository for SqliteGoodsRepository {
    async fn create_goods(&self, goods: &Goods) -> Result<(), DomainError> {
        goods.validate()?;
        sqlx::query(
            r#"INSERT INTO goods (
                id, tenant_id, category_id, goods_code, name, spec_base, image_url,
                base_unit_id, track_batch, track_expiry, track_serial, is_service,
                is_bom_root, purchase_allowed, sales_allowed, production_consumable,
                manufactured, track_inventory, allow_negative_stock,
                reference_purchase_price, reference_sale_price, minimum_stock,
                maximum_stock, tax_rate, note, active, merged_to_goods_id,
                created_at, updated_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,
                      ?20,?21,?22,?23,?24,?25,?26,?27,?28,?29)"#,
        )
        .bind(goods.id.to_string())
        .bind(goods.tenant_id.to_string())
        .bind(goods.category_id.map(|id| id.to_string()))
        .bind(&goods.goods_code)
        .bind(&goods.name)
        .bind(&goods.spec_base)
        .bind(&goods.image_url)
        .bind(goods.base_unit_id.map(|id| id.to_string()))
        .bind(i64::from(goods.flags.has_batch))
        .bind(i64::from(goods.flags.has_expire))
        .bind(i64::from(goods.flags.has_serial_number))
        .bind(i64::from(goods.flags.is_service))
        .bind(i64::from(goods.flags.is_bom_root))
        .bind(i64::from(goods.flags.purchase_allowed))
        .bind(i64::from(goods.flags.sales_allowed))
        .bind(i64::from(goods.flags.production_consumable))
        .bind(i64::from(goods.flags.manufactured))
        .bind(i64::from(goods.flags.track_inventory))
        .bind(i64::from(goods.flags.allow_negative_stock))
        .bind(goods.reference_purchase_price.map(Price6::raw))
        .bind(goods.reference_sale_price.map(Price6::raw))
        .bind(goods.minimum_stock.map(Qty4::raw))
        .bind(goods.maximum_stock.map(Qty4::raw))
        .bind(goods.tax_rate.raw())
        .bind(&goods.note)
        .bind(i64::from(goods.active))
        .bind(goods.merged_to_goods_id.map(|id| id.to_string()))
        .bind(support::timestamp(goods.created_at))
        .bind(support::timestamp(goods.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_write_error)?;
        Ok(())
    }

    async fn update_goods(&self, goods: &Goods) -> Result<(), DomainError> {
        goods.validate()?;
        let result = sqlx::query(
            r#"UPDATE goods SET
                category_id=?3, name=?4, spec_base=?5, image_url=?6, base_unit_id=?7,
                track_batch=?8, track_expiry=?9, track_serial=?10, is_service=?11,
                is_bom_root=?12, purchase_allowed=?13, sales_allowed=?14,
                production_consumable=?15, manufactured=?16, track_inventory=?17,
                allow_negative_stock=?18, reference_purchase_price=?19,
                reference_sale_price=?20, minimum_stock=?21, maximum_stock=?22,
                tax_rate=?23, note=?24, active=?25, merged_to_goods_id=?26, updated_at=?27
               WHERE tenant_id=?1 AND id=?2"#,
        )
        .bind(goods.tenant_id.to_string())
        .bind(goods.id.to_string())
        .bind(goods.category_id.map(|id| id.to_string()))
        .bind(&goods.name)
        .bind(&goods.spec_base)
        .bind(&goods.image_url)
        .bind(goods.base_unit_id.map(|id| id.to_string()))
        .bind(i64::from(goods.flags.has_batch))
        .bind(i64::from(goods.flags.has_expire))
        .bind(i64::from(goods.flags.has_serial_number))
        .bind(i64::from(goods.flags.is_service))
        .bind(i64::from(goods.flags.is_bom_root))
        .bind(i64::from(goods.flags.purchase_allowed))
        .bind(i64::from(goods.flags.sales_allowed))
        .bind(i64::from(goods.flags.production_consumable))
        .bind(i64::from(goods.flags.manufactured))
        .bind(i64::from(goods.flags.track_inventory))
        .bind(i64::from(goods.flags.allow_negative_stock))
        .bind(goods.reference_purchase_price.map(Price6::raw))
        .bind(goods.reference_sale_price.map(Price6::raw))
        .bind(goods.minimum_stock.map(Qty4::raw))
        .bind(goods.maximum_stock.map(Qty4::raw))
        .bind(goods.tax_rate.raw())
        .bind(&goods.note)
        .bind(i64::from(goods.active))
        .bind(goods.merged_to_goods_id.map(|id| id.to_string()))
        .bind(support::timestamp(goods.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_write_error)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("物料不存在"));
        }
        Ok(())
    }

    async fn find_goods(
        &self,
        tenant_id: TenantId,
        id: GoodsId,
    ) -> Result<Option<Goods>, DomainError> {
        let row = sqlx::query(
            "SELECT g.*, u.name AS base_unit_name FROM goods g \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE g.tenant_id=?1 AND g.id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        row.map(|row| map_goods(&row)).transpose()
    }

    async fn find_goods_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<Goods>, DomainError> {
        let row = sqlx::query(
            "SELECT g.*, u.name AS base_unit_name FROM goods g \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE g.tenant_id=?1 AND g.goods_code=?2",
        )
        .bind(tenant_id.to_string())
        .bind(code.trim().to_uppercase())
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        row.map(|row| map_goods(&row)).transpose()
    }

    async fn create_sku(&self, sku: &Sku) -> Result<(), DomainError> {
        sku.validate()?;
        sqlx::query(
            r#"INSERT INTO skus (
                id, tenant_id, goods_id, sku_code, package_spec, unit_id,
                conversion_rate, barcode, is_enabled, created_at, updated_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)"#,
        )
        .bind(sku.id.to_string())
        .bind(sku.tenant_id.to_string())
        .bind(sku.goods_id.to_string())
        .bind(&sku.sku_code)
        .bind(&sku.package_spec)
        .bind(sku.unit_id.map(|id| id.to_string()))
        .bind(sku.conversion_rate.raw())
        .bind(&sku.barcode)
        .bind(i64::from(sku.active))
        .bind(support::timestamp(sku.created_at))
        .bind(support::timestamp(sku.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_write_error)?;
        Ok(())
    }

    async fn update_sku(&self, sku: &Sku) -> Result<(), DomainError> {
        sku.validate()?;
        let result = sqlx::query(
            r#"UPDATE skus SET package_spec=?3, unit_id=?4, conversion_rate=?5,
                   barcode=?6, is_enabled=?7, updated_at=?8
               WHERE tenant_id=?1 AND id=?2"#,
        )
        .bind(sku.tenant_id.to_string())
        .bind(sku.id.to_string())
        .bind(&sku.package_spec)
        .bind(sku.unit_id.map(|id| id.to_string()))
        .bind(sku.conversion_rate.raw())
        .bind(&sku.barcode)
        .bind(i64::from(sku.active))
        .bind(support::timestamp(sku.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_write_error)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("SKU 不存在"));
        }
        Ok(())
    }

    async fn find_sku(&self, tenant_id: TenantId, id: SkuId) -> Result<Option<Sku>, DomainError> {
        let row = sqlx::query(
            "SELECT s.*, u.name AS unit_name FROM skus s \
             LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             WHERE s.tenant_id=?1 AND s.id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        row.map(|row| map_sku(&row)).transpose()
    }

    async fn find_sku_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<Sku>, DomainError> {
        let row = sqlx::query(
            "SELECT s.*, u.name AS unit_name FROM skus s \
             LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             WHERE s.tenant_id=?1 AND s.sku_code=?2",
        )
        .bind(tenant_id.to_string())
        .bind(code.trim().to_uppercase())
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        row.map(|row| map_sku(&row)).transpose()
    }

    async fn list_skus(
        &self,
        tenant_id: TenantId,
        goods_id: Option<GoodsId>,
    ) -> Result<Vec<Sku>, DomainError> {
        let rows = if let Some(goods_id) = goods_id {
            sqlx::query(
                "SELECT s.*, u.name AS unit_name FROM skus s \
                 LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
                 WHERE s.tenant_id=?1 AND s.goods_id=?2 ORDER BY s.sku_code",
            )
            .bind(tenant_id.to_string())
            .bind(goods_id.to_string())
            .fetch_all(&self.pool)
            .await
        } else {
            sqlx::query(
                "SELECT s.*, u.name AS unit_name FROM skus s \
                 LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
                 WHERE s.tenant_id=?1 ORDER BY s.sku_code",
            )
            .bind(tenant_id.to_string())
            .fetch_all(&self.pool)
            .await
        }
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        rows.iter().map(map_sku).collect()
    }

    async fn create_sku_unit(&self, unit: &SkuUnit) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO sku_units \
             (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        )
        .bind(unit.id.to_string())
        .bind(unit.tenant_id.to_string())
        .bind(unit.sku_id.to_string())
        .bind(&unit.name)
        .bind(unit.factor_to_base.raw())
        .bind(i64::from(unit.is_base))
        .bind(i64::from(unit.active))
        .bind(support::timestamp(unit.created_at))
        .bind(support::timestamp(unit.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_write_error)?;
        Ok(())
    }

    async fn list_sku_units(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
    ) -> Result<Vec<SkuUnit>, DomainError> {
        let rows = sqlx::query(
            "SELECT * FROM sku_units WHERE tenant_id=?1 AND sku_id=?2 ORDER BY is_base DESC,name",
        )
        .bind(tenant_id.to_string())
        .bind(sku_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        rows.iter()
            .map(|row| {
                Ok(SkuUnit {
                    id: parse_id(&support::text(row, "id")?)?,
                    tenant_id: parse_id(&support::text(row, "tenant_id")?)?,
                    sku_id: parse_id(&support::text(row, "sku_id")?)?,
                    name: support::text(row, "name")?,
                    factor_to_base: Rate6::from_raw(support::integer(row, "factor_to_base")?),
                    is_base: support::boolean(row, "is_base")?,
                    active: support::boolean(row, "active")?,
                    created_at: support::datetime(row, "created_at")?,
                    updated_at: support::datetime(row, "updated_at")?,
                })
            })
            .collect()
    }

    async fn bind_product_sku(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
        sku_id: SkuId,
        created_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<ProductSkuBinding, DomainError> {
        let product_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM products WHERE tenant_id=?1 AND id=?2)",
        )
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .fetch_one(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        if !product_exists {
            return Err(DomainError::not_found("旧商品不存在"));
        }
        let sku_goods: Option<String> =
            sqlx::query_scalar("SELECT goods_id FROM skus WHERE tenant_id=?1 AND id=?2")
                .bind(tenant_id.to_string())
                .bind(sku_id.to_string())
                .fetch_optional(&self.pool)
                .await
                .map_err(|error| DomainError::from(InfraError::from(error)))?;
        let Some(_) = sku_goods else {
            return Err(DomainError::not_found("SKU 不存在"));
        };
        // The legacy product and v2 goods are separate identities. Explicit
        // existence checks above preserve that bridge without inferring equality.
        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) \
             VALUES (?1,?2,?3,?4) \
             ON CONFLICT(tenant_id,product_id) DO UPDATE SET \
               sku_id=excluded.sku_id,created_at=excluded.created_at",
        )
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .bind(sku_id.to_string())
        .bind(support::timestamp(created_at))
        .execute(&self.pool)
        .await
        .map_err(map_write_error)?;
        Ok(ProductSkuBinding {
            tenant_id,
            product_id,
            sku_id,
            created_at,
        })
    }

    async fn list_product_sku_bindings(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<ProductSkuBinding>, DomainError> {
        let rows = sqlx::query(
            "SELECT product_id,sku_id,created_at FROM product_sku_bindings \
             WHERE tenant_id=?1 ORDER BY product_id",
        )
        .bind(tenant_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        rows.iter()
            .map(|row| {
                Ok(ProductSkuBinding {
                    tenant_id,
                    product_id: parse_id(&support::text(row, "product_id")?)?,
                    sku_id: parse_id(&support::text(row, "sku_id")?)?,
                    created_at: support::datetime(row, "created_at")?,
                })
            })
            .collect()
    }
}

fn map_goods(row: &sqlx::sqlite::SqliteRow) -> Result<Goods, DomainError> {
    let optional_raw = |name: &str| -> Result<Option<i64>, DomainError> {
        row.try_get::<Option<i64>, _>(name)
            .map_err(|error| DomainError::infrastructure(error.to_string()))
    };
    Ok(Goods {
        id: parse_id(&support::text(row, "id")?)?,
        tenant_id: parse_id(&support::text(row, "tenant_id")?)?,
        category_id: optional_id(row, "category_id")?,
        goods_code: support::text(row, "goods_code")?,
        name: support::text(row, "name")?,
        spec_base: support::optional_text(row, "spec_base")?,
        image_url: support::optional_text(row, "image_url")?,
        base_unit_id: optional_id(row, "base_unit_id")?,
        base_unit_name: support::optional_text(row, "base_unit_name")?.unwrap_or_default(),
        flags: GoodsFlags {
            has_batch: support::boolean(row, "track_batch")?,
            has_expire: support::boolean(row, "track_expiry")?,
            has_serial_number: support::boolean(row, "track_serial")?,
            is_service: support::boolean(row, "is_service")?,
            is_bom_root: support::boolean(row, "is_bom_root")?,
            purchase_allowed: support::boolean(row, "purchase_allowed")?,
            sales_allowed: support::boolean(row, "sales_allowed")?,
            production_consumable: support::boolean(row, "production_consumable")?,
            manufactured: support::boolean(row, "manufactured")?,
            track_inventory: support::boolean(row, "track_inventory")?,
            allow_negative_stock: support::boolean(row, "allow_negative_stock")?,
        },
        reference_purchase_price: optional_raw("reference_purchase_price")?.map(Price6::from_raw),
        reference_sale_price: optional_raw("reference_sale_price")?.map(Price6::from_raw),
        minimum_stock: optional_raw("minimum_stock")?.map(Qty4::from_raw),
        maximum_stock: optional_raw("maximum_stock")?.map(Qty4::from_raw),
        tax_rate: Rate6::from_raw(support::integer(row, "tax_rate")?),
        note: support::optional_text(row, "note")?,
        active: support::boolean(row, "active")?,
        merged_to_goods_id: optional_id(row, "merged_to_goods_id")?,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

fn map_sku(row: &sqlx::sqlite::SqliteRow) -> Result<Sku, DomainError> {
    Ok(Sku {
        id: parse_id(&support::text(row, "id")?)?,
        tenant_id: parse_id(&support::text(row, "tenant_id")?)?,
        goods_id: parse_id(&support::text(row, "goods_id")?)?,
        sku_code: support::text(row, "sku_code")?,
        barcode: support::optional_text(row, "barcode")?,
        package_spec: support::optional_text(row, "package_spec")?,
        unit_id: optional_id(row, "unit_id")?,
        unit_name: support::optional_text(row, "unit_name")?.unwrap_or_default(),
        conversion_rate: Rate6::from_raw(support::integer(row, "conversion_rate")?),
        active: support::boolean(row, "is_enabled")?,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

fn parse_id<T: std::str::FromStr>(value: &str) -> Result<T, DomainError>
where
    T::Err: std::fmt::Display,
{
    value
        .parse()
        .map_err(|error| DomainError::infrastructure(format!("无效 UUID `{value}`: {error}")))
}

fn optional_id<T>(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<Option<T>, DomainError>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    support::optional_text(row, name)?
        .map(|value| parse_id(&value))
        .transpose()
}

fn map_write_error(error: sqlx::Error) -> DomainError {
    if let Some(database_error) = error.as_database_error()
        && database_error.is_unique_violation()
    {
        return DomainError::conflict("编码或唯一约束冲突");
    }
    if let Some(database_error) = error.as_database_error()
        && database_error.is_foreign_key_violation()
    {
        return DomainError::validation("关联的租户、分类、单位或物料不存在");
    }
    DomainError::infrastructure(error.to_string())
}
