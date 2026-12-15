use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use sqlx::{AssertSqlSafe, FromRow, Postgres, QueryBuilder, Row};
use uuid::Uuid;

use jxc_application::naming_goods_column;
use jxc_domain::*;

use crate::{
    error::{InfraError, database_to_domain},
    mapping::{parse_alias_source, parse_alias_type, parse_partner_role},
    repositories::master_data::{PartnerRow, ProductRow, WarehouseRow},
};

#[derive(Debug, FromRow)]
pub(crate) struct CategoryRow {
    id: Uuid,
    tenant_id: Uuid,
    parent_id: Option<Uuid>,
    code: String,
    name: String,
    sort_order: i32,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl CategoryRow {
    pub(crate) fn into_category(self, kind: CategoryKind) -> Category {
        Category {
            id: self.id.into(),
            tenant_id: self.tenant_id.into(),
            kind,
            parent_id: self.parent_id.map(Into::into),
            code: self.code,
            name: self.name,
            sort_order: self.sort_order,
            active: self.active,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct UnitRow {
    id: Uuid,
    tenant_id: Uuid,
    product_id: Uuid,
    name: String,
    factor_to_base: Decimal,
    is_base: bool,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<UnitRow> for ProductUnit {
    fn from(row: UnitRow) -> Self {
        Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            product_id: row.product_id.into(),
            name: row.name,
            factor_to_base: row.factor_to_base,
            is_base: row.is_base,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct AliasRow {
    id: Uuid,
    tenant_id: Uuid,
    owner_id: Uuid,
    #[sqlx(default)]
    goods_id: Option<Uuid>,
    alias_type: String,
    name: String,
    sort_order: i32,
    source: String,
    active: bool,
    historical_changed_at: Option<DateTime<Utc>>,
    changed_by: Option<Uuid>,
    reason: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl AliasRow {
    pub(crate) fn into_alias(self, kind: NameOwnerKind) -> Alias {
        Alias {
            id: self.id.into(),
            tenant_id: self.tenant_id.into(),
            owner_kind: kind,
            owner_id: self.owner_id,
            goods_id: self.goods_id.map(Into::into),
            alias_type: parse_alias_type(&self.alias_type).unwrap_or(AliasType::Name),
            name: self.name,
            sort_order: self.sort_order,
            source: parse_alias_source(&self.source).unwrap_or(AliasSource::Manual),
            active: self.active,
            historical_changed_at: self.historical_changed_at,
            changed_by: self.changed_by.map(Into::into),
            reason: self.reason,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct ProductBarcodeRow {
    id: Uuid,
    tenant_id: Uuid,
    product_id: Uuid,
    #[sqlx(default)]
    sku_id: Option<Uuid>,
    code_type: String,
    code_value: String,
    is_primary: bool,
    active: bool,
    valid_from: Option<NaiveDate>,
    valid_to: Option<NaiveDate>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<ProductBarcodeRow> for ProductBarcode {
    type Error = InfraError;

    fn try_from(row: ProductBarcodeRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            product_id: row.product_id.into(),
            sku_id: row.sku_id.map(Into::into),
            code_type: parse_barcode_type(&row.code_type)?,
            code_value: row.code_value,
            is_primary: row.is_primary,
            active: row.active,
            valid_from: row.valid_from,
            valid_to: row.valid_to,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct ProductBarcodeSkuRow {
    id: Uuid,
    tenant_id: Uuid,
    product_id: Uuid,
    #[sqlx(default)]
    sku_id: Option<Uuid>,
    code_type: String,
    code_value: String,
    is_primary: bool,
    active: bool,
    valid_from: Option<NaiveDate>,
    valid_to: Option<NaiveDate>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    sku: String,
}

pub(crate) fn parse_barcode_type(value: &str) -> Result<jxc_domain::BarcodeType, InfraError> {
    match value {
        "ean13" => Ok(jxc_domain::BarcodeType::Ean13),
        "ean8" => Ok(jxc_domain::BarcodeType::Ean8),
        "upc_a" => Ok(jxc_domain::BarcodeType::UpcA),
        "scale_plu" => Ok(jxc_domain::BarcodeType::ScalePlu),
        "supplier" => Ok(jxc_domain::BarcodeType::Supplier),
        "case" => Ok(jxc_domain::BarcodeType::Case),
        _ => Err(InfraError::message(format!("未知条码类型：{value}"))),
    }
}

#[derive(Debug, FromRow)]
struct LinkRow {
    id: Uuid,
    tenant_id: Uuid,
    product_id: Uuid,
    #[sqlx(default)]
    goods_id: Option<Uuid>,
    partner_id: Option<Uuid>,
    partner_role: String,
    product_name: Option<String>,
    product_code: Option<String>,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<LinkRow> for ProductPartnerLink {
    type Error = InfraError;

    fn try_from(row: LinkRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            product_id: row.product_id.into(),
            goods_id: row.goods_id.map(Into::into),
            partner_id: row.partner_id.map(Into::into),
            partner_role: parse_partner_role(&row.partner_role)?,
            product_name: row.product_name,
            product_code: row.product_code,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

pub(crate) async fn load_product_partner_link(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    id: ProductPartnerLinkId,
) -> Result<Option<ProductPartnerLink>, InfraError> {
    let row = sqlx::query_as::<_, LinkRow>(
        "SELECT id, tenant_id, product_id, goods_id, partner_id, partner_role, product_name, product_code, active, created_at, updated_at FROM product_partner_links WHERE tenant_id=$1 AND id=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(&mut *tx)
    .await?;
    row.map(TryFrom::try_from).transpose()
}

pub struct PgCatalogRepository {
    pool: sqlx::PgPool,
}

impl PgCatalogRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

fn category_table(kind: CategoryKind) -> &'static str {
    match kind {
        CategoryKind::Product => "product_categories",
        CategoryKind::Partner => "partner_categories",
        CategoryKind::Warehouse => "warehouse_categories",
    }
}

fn naming_tables(kind: NameOwnerKind) -> &'static str {
    match kind {
        NameOwnerKind::Product => "product_aliases",
        NameOwnerKind::Partner => "partner_aliases",
        NameOwnerKind::Warehouse => "warehouse_aliases",
    }
}

fn category_predicate(
    query: &mut QueryBuilder<Postgres>,
    tenant_id: TenantId,
    table: &str,
    column: &str,
    category_id: Option<CategoryId>,
    include_descendants: bool,
) {
    if let Some(category_id) = category_id {
        if include_descendants {
            query.push(" AND ");
            query.push(column);
            query.push(" IN (WITH RECURSIVE tree AS (SELECT id FROM ");
            query.push(table);
            query.push(" WHERE tenant_id = ");
            query.push_bind(tenant_id.as_uuid());
            query.push(" AND id = ");
            query.push_bind(category_id.as_uuid());
            query.push(" UNION SELECT c.id FROM ");
            query.push(table);
            query.push(" c JOIN tree t ON c.parent_id = t.id WHERE c.tenant_id = ");
            query.push_bind(tenant_id.as_uuid());
            query.push(") SELECT id FROM tree)");
        } else {
            query.push(" AND ");
            query.push(column);
            query.push(" = ");
            query.push_bind(category_id.as_uuid());
        }
    }
}

fn product_category_predicate(
    query: &mut QueryBuilder<Postgres>,
    tenant_id: TenantId,
    category_id: Option<CategoryId>,
    include_descendants: bool,
) {
    let Some(category_id) = category_id else {
        return;
    };
    // 已绑定商品只按 goods.category_id 筛选；物料分类为 NULL 时不回退旧分类。
    query.push(
        " AND CASE WHEN EXISTS (SELECT 1 FROM product_sku_bindings b \
                 WHERE b.tenant_id=p.tenant_id AND b.product_id=p.id) \
             THEN (SELECT g.category_id FROM product_sku_bindings b \
                   JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                   JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
                  WHERE b.tenant_id=p.tenant_id AND b.product_id=p.id) \
             ELSE p.category_id END",
    );
    if include_descendants {
        query.push(" IN (WITH RECURSIVE tree AS (SELECT id FROM product_categories ");
        query.push("WHERE tenant_id = ");
        query.push_bind(tenant_id.as_uuid());
        query.push(" AND id = ");
        query.push_bind(category_id.as_uuid());
        query.push(
            " UNION SELECT c.id FROM product_categories c \
                     JOIN tree t ON c.parent_id=t.id WHERE c.tenant_id = ",
        );
        query.push_bind(tenant_id.as_uuid());
        query.push(") SELECT id FROM tree)");
    } else {
        query.push(" = ");
        query.push_bind(category_id.as_uuid());
    }
}

fn name_predicate(
    query: &mut QueryBuilder<Postgres>,
    query_value: &CatalogQuery,
    code_column: &str,
    name_column: &str,
    aliases: &str,
    include_linked_partners: bool,
) {
    if let Some(keyword) = query_value
        .keyword
        .as_deref()
        .filter(|v| !v.trim().is_empty())
    {
        let pattern = format!("%{}%", keyword.trim());
        query.push(" AND (");
        query.push(code_column);
        query.push(" ILIKE ");
        query.push_bind(pattern.clone());
        query.push(" OR ");
        query.push(name_column);
        query.push(" ILIKE ");
        query.push_bind(pattern.clone());
        if include_linked_partners {
            // 仅商品表有 specification 列，往来单位/仓库搜索不拼接该条件。
            query.push(" OR p.specification ILIKE ");
            query.push_bind(pattern.clone());
            query.push(
                " OR EXISTS (SELECT 1 FROM product_sku_bindings b \
                   JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                   JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
                  WHERE b.tenant_id=p.tenant_id AND b.product_id=p.id \
                    AND (g.name ILIKE ",
            );
            query.push_bind(pattern.clone());
            query.push(" OR g.spec_base ILIKE ");
            query.push_bind(pattern.clone());
            query.push("))");
        }
        query.push(" OR EXISTS (SELECT 1 FROM ");
        query.push(aliases);
        query.push(" a WHERE a.tenant_id = p.tenant_id AND a.owner_id = p.id AND a.active AND a.name ILIKE ");
        query.push_bind(pattern.clone());
        query.push(")");
        if include_linked_partners {
            query.push(" OR EXISTS (SELECT 1 FROM product_partner_links ppl LEFT JOIN partners partner ON partner.tenant_id=ppl.tenant_id AND partner.id=ppl.partner_id WHERE ppl.tenant_id=p.tenant_id AND ppl.product_id=p.id AND ppl.active AND (ppl.product_name ILIKE ");
            query.push_bind(pattern.clone());
            query.push(" OR ppl.product_code ILIKE ");
            query.push_bind(pattern.clone());
            query.push(" OR partner.code ILIKE ");
            query.push_bind(pattern.clone());
            query.push(" OR partner.name ILIKE ");
            query.push_bind(pattern.clone());
            query.push(" OR EXISTS (SELECT 1 FROM partner_aliases pa WHERE pa.tenant_id=partner.tenant_id AND pa.owner_id=partner.id AND pa.active AND pa.name ILIKE ");
            query.push_bind(pattern);
            query.push(")))");
        }
        query.push(")");
    }
}

#[async_trait]
impl CatalogRepository for PgCatalogRepository {
    async fn categories(
        &self,
        tenant_id: TenantId,
        kind: CategoryKind,
    ) -> Result<Vec<Category>, DomainError> {
        let sql = format!(
            "SELECT id, tenant_id, parent_id, code, name, sort_order, active, created_at, updated_at FROM {} WHERE tenant_id=$1 ORDER BY sort_order, code, id",
            category_table(kind)
        );
        let rows = sqlx::query_as::<_, CategoryRow>(AssertSqlSafe(sql))
            .bind(tenant_id.as_uuid())
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(rows
            .into_iter()
            .map(|row| row.into_category(kind))
            .collect())
    }

    async fn category(
        &self,
        tenant_id: TenantId,
        id: CategoryId,
    ) -> Result<Option<Category>, DomainError> {
        let mut found = None;
        for kind in [
            CategoryKind::Product,
            CategoryKind::Partner,
            CategoryKind::Warehouse,
        ] {
            let sql = format!(
                "SELECT id, tenant_id, parent_id, code, name, sort_order, active, created_at, updated_at FROM {} WHERE tenant_id=$1 AND id=$2",
                category_table(kind)
            );
            if let Some(row) = sqlx::query_as::<_, CategoryRow>(AssertSqlSafe(sql))
                .bind(tenant_id.as_uuid())
                .bind(id.as_uuid())
                .fetch_optional(&self.pool)
                .await
                .map_err(database_to_domain)?
            {
                found = Some(row.into_category(kind));
                break;
            }
        }
        Ok(found)
    }

    async fn units(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Vec<ProductUnit>, DomainError> {
        let rows = sqlx::query_as::<_, UnitRow>(
            "SELECT id, tenant_id, product_id, name, factor_to_base, is_base, active, created_at, updated_at FROM product_units WHERE tenant_id=$1 AND product_id=$2 ORDER BY is_base DESC, name, id",
        )
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn unit(
        &self,
        tenant_id: TenantId,
        id: ProductUnitId,
    ) -> Result<Option<ProductUnit>, DomainError> {
        sqlx::query_as::<_, UnitRow>(
            "SELECT id, tenant_id, product_id, name, factor_to_base, is_base, active, created_at, updated_at FROM product_units WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map(|row| row.map(Into::into))
        .map_err(database_to_domain)
    }

    async fn barcodes(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Vec<ProductBarcode>, DomainError> {
        let rows = sqlx::query_as::<_, ProductBarcodeRow>(
            "SELECT id, tenant_id, product_id, sku_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at FROM product_barcodes WHERE tenant_id=$1 AND product_id=$2 ORDER BY is_primary DESC, created_at, id",
        )
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        rows.into_iter()
            .map(|row| row.try_into().map_err(DomainError::from))
            .collect()
    }

    async fn barcode(
        &self,
        tenant_id: TenantId,
        id: ProductBarcodeId,
    ) -> Result<Option<ProductBarcode>, DomainError> {
        sqlx::query_as::<_, ProductBarcodeRow>(
            "SELECT id, tenant_id, product_id, sku_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at FROM product_barcodes WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?
        .map(|row| row.try_into().map_err(DomainError::from))
        .transpose()
    }

    async fn active_barcode_by_code(
        &self,
        tenant_id: TenantId,
        code_value: &str,
    ) -> Result<Option<ProductBarcode>, DomainError> {
        sqlx::query_as::<_, ProductBarcodeRow>(
            "SELECT id, tenant_id, product_id, sku_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at FROM product_barcodes WHERE tenant_id=$1 AND code_value=$2 AND active AND (valid_from IS NULL OR valid_from <= CURRENT_DATE) AND (valid_to IS NULL OR valid_to >= CURRENT_DATE)",
        )
        .bind(tenant_id.as_uuid())
        .bind(code_value)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?
        .map(|row| row.try_into().map_err(DomainError::from))
        .transpose()
    }

    async fn barcode_by_code(
        &self,
        tenant_id: TenantId,
        code_value: &str,
    ) -> Result<Option<ProductBarcode>, DomainError> {
        sqlx::query_as::<_, ProductBarcodeRow>(
            "SELECT id, tenant_id, product_id, sku_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at FROM product_barcodes WHERE tenant_id=$1 AND code_value=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(code_value)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?
        .map(|row| row.try_into().map_err(DomainError::from))
        .transpose()
    }

    async fn product_sku_binding(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Option<ProductSkuBinding>, DomainError> {
        let row = sqlx::query(
            "SELECT sku_id,created_at FROM product_sku_bindings WHERE tenant_id=$1 AND product_id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| {
            Ok(ProductSkuBinding {
                tenant_id,
                product_id,
                sku_id: SkuId::from(
                    row.try_get::<Uuid, _>("sku_id")
                        .map_err(database_to_domain)?,
                ),
                created_at: row
                    .try_get::<DateTime<Utc>, _>("created_at")
                    .map_err(database_to_domain)?,
            })
        })
        .transpose()
    }

    async fn all_barcodes_with_sku(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<(ProductBarcode, String)>, DomainError> {
        let rows = sqlx::query_as::<_, ProductBarcodeSkuRow>(
            "SELECT pb.id, pb.tenant_id, pb.product_id, pb.sku_id, pb.code_type, pb.code_value, pb.is_primary, pb.active, pb.valid_from, pb.valid_to, pb.created_at, pb.updated_at, p.sku FROM product_barcodes pb JOIN products p ON p.id = pb.product_id WHERE pb.tenant_id=$1 ORDER BY p.sku, pb.is_primary DESC, pb.code_type, pb.code_value",
        )
        .bind(tenant_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        rows.into_iter()
            .map(|row| {
                let sku = row.sku.clone();
                let barcode = ProductBarcode {
                    id: row.id.into(),
                    tenant_id: row.tenant_id.into(),
                    product_id: row.product_id.into(),
                    sku_id: row.sku_id.map(Into::into),
                    code_type: parse_barcode_type(&row.code_type)?,
                    code_value: row.code_value,
                    is_primary: row.is_primary,
                    active: row.active,
                    valid_from: row.valid_from,
                    valid_to: row.valid_to,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                };
                Ok((barcode, sku))
            })
            .collect::<Result<Vec<_>, InfraError>>()
            .map_err(DomainError::from)
    }

    async fn alias(&self, tenant_id: TenantId, id: AliasId) -> Result<Option<Alias>, DomainError> {
        for kind in [
            NameOwnerKind::Product,
            NameOwnerKind::Partner,
            NameOwnerKind::Warehouse,
        ] {
            let table = naming_tables(kind);
            let goods_column = naming_goods_column(kind, "");
            let sql = format!(
                "SELECT id, tenant_id, owner_id, {goods_column}, alias_type, name, sort_order, source, active, historical_changed_at, changed_by, reason, created_at, updated_at FROM {table} WHERE tenant_id=$1 AND id=$2"
            );
            if let Some(row) = sqlx::query_as::<_, AliasRow>(AssertSqlSafe(sql))
                .bind(tenant_id.as_uuid())
                .bind(id.as_uuid())
                .fetch_optional(&self.pool)
                .await
                .map_err(database_to_domain)?
            {
                return Ok(Some(row.into_alias(kind)));
            }
        }
        Ok(None)
    }

    async fn alias_by_sort_order(
        &self,
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: Uuid,
        sort_order: i32,
    ) -> Result<Option<Alias>, DomainError> {
        let table = naming_tables(owner_kind);
        let goods_column = naming_goods_column(owner_kind, "");
        let sql = format!(
            "SELECT id, tenant_id, owner_id, {goods_column}, alias_type, name, sort_order, source, active, historical_changed_at, changed_by, reason, created_at, updated_at FROM {table} WHERE tenant_id=$1 AND owner_id=$2 AND alias_type='name' AND sort_order=$3"
        );
        let row = sqlx::query_as::<_, AliasRow>(AssertSqlSafe(sql))
            .bind(tenant_id.as_uuid())
            .bind(owner_id)
            .bind(sort_order)
            .fetch_optional(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(row.map(|row| row.into_alias(owner_kind)))
    }

    async fn display_alias(
        &self,
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: Uuid,
    ) -> Result<Option<Alias>, DomainError> {
        let table = naming_tables(owner_kind);
        let goods_column = naming_goods_column(owner_kind, "a");
        let sql = format!(
            "SELECT a.id, a.tenant_id, a.owner_id, {goods_column}, a.alias_type, a.name, a.sort_order, a.source, a.active, a.historical_changed_at, a.changed_by, a.reason, a.created_at, a.updated_at FROM name_display_preferences p JOIN {table} a ON a.tenant_id=p.tenant_id AND a.id=p.alias_id WHERE p.tenant_id=$1 AND p.owner_kind=$2 AND p.owner_id=$3 AND a.owner_id=$3 AND a.active AND a.alias_type='name'"
        );
        let row = sqlx::query_as::<_, AliasRow>(AssertSqlSafe(sql))
            .bind(tenant_id.as_uuid())
            .bind(owner_kind.as_str())
            .bind(owner_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(row.map(|row| row.into_alias(owner_kind)))
    }

    async fn aliases(
        &self,
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: Uuid,
        goods_id: Option<GoodsId>,
        pagination: Pagination,
    ) -> Result<Page<Alias>, DomainError> {
        let table = naming_tables(owner_kind);
        let goods_column = naming_goods_column(owner_kind, "");
        let aggregate_goods = owner_kind == NameOwnerKind::Product && goods_id.is_some();
        let mut count =
            QueryBuilder::<Postgres>::new(format!("SELECT COUNT(*) FROM {table} WHERE tenant_id="));
        count.push_bind(tenant_id.as_uuid());
        if aggregate_goods {
            count.push(" AND EXISTS (SELECT 1 FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=");
            count.push_bind(tenant_id.as_uuid());
            count.push(" AND b.product_id=");
            count.push_bind(owner_id);
            count.push(" AND s.goods_id=");
            count.push_bind(goods_id.map(|id| id.as_uuid()));
            count.push(format!(") AND ({goods_column}="));
            count.push_bind(goods_id.map(|id| id.as_uuid()));
            count.push(format!(
                " OR ({goods_column} IS NULL AND owner_id IN (SELECT b.product_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id="
            ));
            count.push_bind(tenant_id.as_uuid());
            count.push(" AND s.goods_id=");
            count.push_bind(goods_id.map(|id| id.as_uuid()));
            count.push(")))");
        } else {
            count.push(" AND owner_id=").push_bind(owner_id);
        }
        let total: i64 = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let mut query = QueryBuilder::<Postgres>::new(format!(
            "SELECT id, tenant_id, owner_id, {goods_column}, alias_type, name, sort_order, source, active, historical_changed_at, changed_by, reason, created_at, updated_at FROM {table} WHERE tenant_id="
        ));
        query.push_bind(tenant_id.as_uuid());
        if aggregate_goods {
            query.push(" AND EXISTS (SELECT 1 FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=");
            query.push_bind(tenant_id.as_uuid());
            query.push(" AND b.product_id=");
            query.push_bind(owner_id);
            query.push(" AND s.goods_id=");
            query.push_bind(goods_id.map(|id| id.as_uuid()));
            query.push(format!(") AND ({goods_column}="));
            query.push_bind(goods_id.map(|id| id.as_uuid()));
            query.push(format!(
                " OR ({goods_column} IS NULL AND owner_id IN (SELECT b.product_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id="
            ));
            query.push_bind(tenant_id.as_uuid());
            query.push(" AND s.goods_id=");
            query.push_bind(goods_id.map(|id| id.as_uuid()));
            query.push(")))");
        } else {
            query.push(" AND owner_id=").push_bind(owner_id);
        }
        query
            .push(" ORDER BY alias_type, sort_order, id LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build_query_as::<AliasRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(Page {
            items: rows
                .into_iter()
                .map(|row| row.into_alias(owner_kind))
                .collect(),
            total,
        })
    }

    async fn product_partner_link(
        &self,
        tenant_id: TenantId,
        id: ProductPartnerLinkId,
    ) -> Result<Option<ProductPartnerLink>, DomainError> {
        let row = sqlx::query_as::<_, LinkRow>(
            "SELECT id, tenant_id, product_id, goods_id, partner_id, partner_role, product_name, product_code, active, created_at, updated_at FROM product_partner_links WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(TryFrom::try_from)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn product_partner_links(
        &self,
        tenant_id: TenantId,
        product_id: Option<ProductId>,
        partner_id: Option<PartnerId>,
        role: Option<PartnerRole>,
        pagination: Pagination,
    ) -> Result<Page<ProductPartnerLink>, DomainError> {
        let mut count = QueryBuilder::<Postgres>::new(
            "SELECT COUNT(*) FROM product_partner_links WHERE tenant_id=",
        );
        count.push_bind(tenant_id.as_uuid());
        if let Some(id) = product_id {
            count.push(" AND (product_id=").push_bind(id.as_uuid());
            count.push(" OR (goods_id IS NOT NULL AND goods_id=(SELECT s.goods_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=product_partner_links.tenant_id AND b.product_id=").push_bind(id.as_uuid()).push(")))");
        }
        if let Some(id) = partner_id {
            count.push(" AND partner_id=").push_bind(id.as_uuid());
        }
        if let Some(role) = role {
            count.push(" AND partner_role=").push_bind(role.as_str());
        }
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT id, tenant_id, product_id, goods_id, partner_id, partner_role, product_name, product_code, active, created_at, updated_at FROM product_partner_links WHERE tenant_id=",
        );
        query.push_bind(tenant_id.as_uuid());
        if let Some(id) = product_id {
            query.push(" AND (product_id=").push_bind(id.as_uuid());
            query.push(" OR (goods_id IS NOT NULL AND goods_id=(SELECT s.goods_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=product_partner_links.tenant_id AND b.product_id=").push_bind(id.as_uuid()).push(")))");
        }
        if let Some(id) = partner_id {
            query.push(" AND partner_id=").push_bind(id.as_uuid());
        }
        if let Some(role) = role {
            query.push(" AND partner_role=").push_bind(role.as_str());
        }
        query
            .push(" ORDER BY created_at DESC, id LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build_query_as::<LinkRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .into_iter()
            .map(TryFrom::try_from)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }

    async fn product_partner_link_for_order(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
        partner_id: PartnerId,
        role: PartnerRole,
    ) -> Result<Option<ProductPartnerLink>, DomainError> {
        let row = sqlx::query_as::<_, LinkRow>(
            "SELECT l.id, l.tenant_id, l.product_id, l.goods_id, l.partner_id, l.partner_role, l.product_name, l.product_code, l.active, l.created_at, l.updated_at FROM product_partner_links l WHERE l.tenant_id=$1 AND l.partner_role=$4 AND l.active AND (l.partner_id=$3 OR l.partner_id IS NULL) AND (l.product_id=$2 OR (l.goods_id IS NOT NULL AND l.goods_id=(SELECT s.goods_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=$1 AND b.product_id=$2))) ORDER BY CASE WHEN l.product_id=$2 THEN 0 ELSE 1 END, (l.partner_id IS NULL) ASC, l.created_at ASC LIMIT 1",
        )
        .bind(tenant_id.as_uuid()).bind(product_id.as_uuid()).bind(partner_id.as_uuid()).bind(role.as_str())
        .fetch_optional(&self.pool).await.map_err(database_to_domain)?;
        row.map(TryFrom::try_from)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn search_products(
        &self,
        tenant_id: TenantId,
        query_value: &CatalogQuery,
        pagination: Pagination,
    ) -> Result<Page<Product>, DomainError> {
        let columns = "id, tenant_id, sku, name, specification, unit, base_unit_id, category_id, purchase_allowed, sales_allowed, production_consumable, manufactured, unit_group_id, reference_purchase_price, reference_sale_price, minimum_stock, maximum_stock, track_inventory, allow_negative_stock, tax_rate, note, active, created_at, updated_at, image_url";
        let mut count =
            QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM products p WHERE p.tenant_id=");
        count.push_bind(tenant_id.as_uuid());
        product_category_predicate(
            &mut count,
            tenant_id,
            query_value.category_id,
            query_value.include_descendants,
        );
        name_predicate(
            &mut count,
            query_value,
            "p.sku",
            "p.name",
            "product_aliases",
            true,
        );
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let mut query = QueryBuilder::<Postgres>::new(format!(
            "SELECT {columns} FROM products p WHERE p.tenant_id="
        ));
        query.push_bind(tenant_id.as_uuid());
        product_category_predicate(
            &mut query,
            tenant_id,
            query_value.category_id,
            query_value.include_descendants,
        );
        name_predicate(
            &mut query,
            query_value,
            "p.sku",
            "p.name",
            "product_aliases",
            true,
        );
        query
            .push(" ORDER BY p.sku, p.id LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build_query_as::<ProductRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(Page {
            items: rows.into_iter().map(Into::into).collect(),
            total,
        })
    }

    async fn search_partners(
        &self,
        tenant_id: TenantId,
        query_value: &CatalogQuery,
        pagination: Pagination,
    ) -> Result<Page<Partner>, DomainError> {
        let columns = "id, tenant_id, kind, is_supplier, is_customer, category_id, address, taxpayer_type, tax_number, invoice_address, invoice_phone, bank_account, credit_limit, payment_term_days, region_id, note, code, name, contact_name, phone, active, created_at, updated_at";
        let mut count =
            QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM partners p WHERE p.tenant_id=");
        count.push_bind(tenant_id.as_uuid());
        category_predicate(
            &mut count,
            tenant_id,
            "partner_categories",
            "p.category_id",
            query_value.category_id,
            query_value.include_descendants,
        );
        name_predicate(
            &mut count,
            query_value,
            "p.code",
            "p.name",
            "partner_aliases",
            false,
        );
        if let Some(roles) = &query_value.roles
            && !roles.is_empty()
        {
            count.push(" AND (");
            for (index, role) in roles.iter().enumerate() {
                if index > 0 {
                    count.push(" OR ");
                }
                count.push(if role == &PartnerRole::Supplier {
                    "p.is_supplier"
                } else {
                    "p.is_customer"
                });
            }
            count.push(")");
        }
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let mut query = QueryBuilder::<Postgres>::new(format!(
            "SELECT {columns} FROM partners p WHERE p.tenant_id="
        ));
        query.push_bind(tenant_id.as_uuid());
        category_predicate(
            &mut query,
            tenant_id,
            "partner_categories",
            "p.category_id",
            query_value.category_id,
            query_value.include_descendants,
        );
        name_predicate(
            &mut query,
            query_value,
            "p.code",
            "p.name",
            "partner_aliases",
            false,
        );
        if let Some(roles) = &query_value.roles
            && !roles.is_empty()
        {
            query.push(" AND (");
            for (index, role) in roles.iter().enumerate() {
                if index > 0 {
                    query.push(" OR ");
                }
                query.push(if role == &PartnerRole::Supplier {
                    "p.is_supplier"
                } else {
                    "p.is_customer"
                });
            }
            query.push(")");
        }
        query
            .push(" ORDER BY p.code, p.id LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build_query_as::<PartnerRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .into_iter()
            .map(TryFrom::try_from)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }

    async fn search_warehouses(
        &self,
        tenant_id: TenantId,
        query_value: &CatalogQuery,
        pagination: Pagination,
    ) -> Result<Page<Warehouse>, DomainError> {
        let columns = "id, tenant_id, code, name, address, category_id, warehouse_type, manager_id, counts_for_availability, note, active, created_at, updated_at";
        let mut count =
            QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM warehouses p WHERE p.tenant_id=");
        count.push_bind(tenant_id.as_uuid());
        category_predicate(
            &mut count,
            tenant_id,
            "warehouse_categories",
            "p.category_id",
            query_value.category_id,
            query_value.include_descendants,
        );
        name_predicate(
            &mut count,
            query_value,
            "p.code",
            "p.name",
            "warehouse_aliases",
            false,
        );
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let mut query = QueryBuilder::<Postgres>::new(format!(
            "SELECT {columns} FROM warehouses p WHERE p.tenant_id="
        ));
        query.push_bind(tenant_id.as_uuid());
        category_predicate(
            &mut query,
            tenant_id,
            "warehouse_categories",
            "p.category_id",
            query_value.category_id,
            query_value.include_descendants,
        );
        name_predicate(
            &mut query,
            query_value,
            "p.code",
            "p.name",
            "warehouse_aliases",
            false,
        );
        query
            .push(" ORDER BY p.code, p.id LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build_query_as::<WarehouseRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(Page {
            items: rows.into_iter().map(Into::into).collect(),
            total,
        })
    }
}
