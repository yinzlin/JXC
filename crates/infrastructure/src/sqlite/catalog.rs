use async_trait::async_trait;
use sqlx::{AssertSqlSafe, Column, QueryBuilder, Row, Sqlite, SqlitePool};
use uuid::Uuid;

use jxc_application::naming_goods_column;
use jxc_domain::*;

use crate::{
    error::{InfraError, database_to_domain},
    mapping::{parse_alias_source, parse_alias_type, parse_partner_role},
    sqlite::{
        repositories::{map_partner, map_product, map_warehouse},
        support::{
            boolean, datetime, decimal, integer, optional_date, optional_datetime, optional_text,
            optional_uuid, text, uuid,
        },
    },
};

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

pub(crate) fn map_category(
    row: &sqlx::sqlite::SqliteRow,
    kind: CategoryKind,
) -> Result<Category, InfraError> {
    Ok(Category {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        kind,
        parent_id: optional_uuid(row, "parent_id")?.map(Into::into),
        code: text(row, "code")?,
        name: text(row, "name")?,
        sort_order: row
            .try_get::<i32, _>("sort_order")
            .map_err(InfraError::from)?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_unit(row: &sqlx::sqlite::SqliteRow) -> Result<ProductUnit, InfraError> {
    Ok(ProductUnit {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        name: text(row, "name")?,
        factor_to_base: decimal(row, "factor_to_base")?,
        is_base: boolean(row, "is_base")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_barcode(row: &sqlx::sqlite::SqliteRow) -> Result<ProductBarcode, InfraError> {
    let code_type = match text(row, "code_type")?.as_str() {
        "ean13" => BarcodeType::Ean13,
        "ean8" => BarcodeType::Ean8,
        "upc_a" => BarcodeType::UpcA,
        "scale_plu" => BarcodeType::ScalePlu,
        "supplier" => BarcodeType::Supplier,
        "case" => BarcodeType::Case,
        value => return Err(InfraError::message(format!("未知条码类型：{value}"))),
    };
    Ok(ProductBarcode {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        sku_id: optional_uuid(row, "sku_id")?.map(Into::into),
        code_type,
        code_value: text(row, "code_value")?,
        is_primary: boolean(row, "is_primary")?,
        active: boolean(row, "active")?,
        valid_from: optional_date(row, "valid_from")?,
        valid_to: optional_date(row, "valid_to")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_alias(
    row: &sqlx::sqlite::SqliteRow,
    kind: NameOwnerKind,
) -> Result<Alias, InfraError> {
    Ok(Alias {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        owner_kind: kind,
        owner_id: uuid(row, "owner_id")?,
        goods_id: if row
            .columns()
            .iter()
            .any(|column| column.name() == "goods_id")
        {
            optional_uuid(row, "goods_id")?.map(Into::into)
        } else {
            None
        },
        alias_type: parse_alias_type(&text(row, "alias_type")?)?,
        name: text(row, "name")?,
        sort_order: integer(row, "sort_order")?
            .try_into()
            .map_err(|_| InfraError::message("别名顺序号超出范围"))?,
        source: parse_alias_source(&text(row, "source")?)?,
        active: boolean(row, "active")?,
        historical_changed_at: optional_datetime(row, "historical_changed_at")?,
        changed_by: optional_uuid(row, "changed_by")?.map(Into::into),
        reason: optional_text(row, "reason")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_link(row: &sqlx::sqlite::SqliteRow) -> Result<ProductPartnerLink, InfraError> {
    Ok(ProductPartnerLink {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        goods_id: optional_uuid(row, "goods_id")?.map(Into::into),
        partner_id: optional_uuid(row, "partner_id")?.map(Into::into),
        partner_role: parse_partner_role(&text(row, "partner_role")?)?,
        product_name: optional_text(row, "product_name")?,
        product_code: optional_text(row, "product_code")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn category_predicate(
    query: &mut QueryBuilder<Sqlite>,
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
            query.push(" IN (WITH RECURSIVE tree(id) AS (SELECT id FROM ");
            query.push(table);
            query.push(" WHERE tenant_id=");
            query.push_bind(tenant_id.to_string());
            query.push(" AND id=");
            query.push_bind(category_id.to_string());
            query.push(" UNION SELECT c.id FROM ");
            query.push(table);
            query.push(" c JOIN tree t ON c.parent_id=t.id WHERE c.tenant_id=");
            query.push_bind(tenant_id.to_string());
            query.push(") SELECT id FROM tree)");
        } else {
            query.push(" AND ");
            query.push(column);
            query.push("=");
            query.push_bind(category_id.to_string());
        }
    }
}

fn product_category_predicate(
    query: &mut QueryBuilder<Sqlite>,
    tenant_id: TenantId,
    category_id: Option<CategoryId>,
    include_descendants: bool,
) {
    let Some(category_id) = category_id else {
        return;
    };
    // 已绑定商品以 goods.category_id 为准；未绑定商品才回退旧商品分类。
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
        query.push(" IN (WITH RECURSIVE tree(id) AS (SELECT id FROM product_categories ");
        query.push("WHERE tenant_id=");
        query.push_bind(tenant_id.to_string());
        query.push(" AND id=");
        query.push_bind(category_id.to_string());
        query.push(
            " UNION SELECT c.id FROM product_categories c \
                     JOIN tree t ON c.parent_id=t.id WHERE c.tenant_id=",
        );
        query.push_bind(tenant_id.to_string());
        query.push(") SELECT id FROM tree)");
    } else {
        query.push(" = ");
        query.push_bind(category_id.to_string());
    }
}

fn name_predicate(
    query: &mut QueryBuilder<Sqlite>,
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
        query.push(" LIKE ");
        query.push_bind(pattern.clone());
        query.push(" OR ");
        query.push(name_column);
        query.push(" LIKE ");
        query.push_bind(pattern.clone());
        if include_linked_partners {
            // 仅商品表有 specification 列，往来单位/仓库搜索不拼接该条件。
            query.push(" OR p.specification LIKE ");
            query.push_bind(pattern.clone());
            query.push(
                " OR EXISTS (SELECT 1 FROM product_sku_bindings b \
                   JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                   JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
                  WHERE b.tenant_id=p.tenant_id AND b.product_id=p.id \
                    AND (g.name LIKE ",
            );
            query.push_bind(pattern.clone());
            query.push(" OR g.spec_base LIKE ");
            query.push_bind(pattern.clone());
            query.push("))");
        }
        query.push(" OR EXISTS (SELECT 1 FROM ");
        query.push(aliases);
        query.push(
            " a WHERE a.tenant_id=p.tenant_id AND a.owner_id=p.id AND a.active=1 AND a.name LIKE ",
        );
        query.push_bind(pattern.clone());
        query.push(")");
        if include_linked_partners {
            query.push(" OR EXISTS (SELECT 1 FROM product_partner_links ppl LEFT JOIN partners partner ON partner.tenant_id=ppl.tenant_id AND partner.id=ppl.partner_id WHERE ppl.tenant_id=p.tenant_id AND ppl.product_id=p.id AND ppl.active=1 AND (ppl.product_name LIKE ");
            query.push_bind(pattern.clone());
            query.push(" OR ppl.product_code LIKE ");
            query.push_bind(pattern.clone());
            query.push(" OR partner.code LIKE ");
            query.push_bind(pattern.clone());
            query.push(" OR partner.name LIKE ");
            query.push_bind(pattern.clone());
            query.push(" OR EXISTS (SELECT 1 FROM partner_aliases pa WHERE pa.tenant_id=partner.tenant_id AND pa.owner_id=partner.id AND pa.active=1 AND pa.name LIKE ");
            query.push_bind(pattern);
            query.push(")))");
        }
        query.push(")");
    }
}

pub struct SqliteCatalogRepository {
    pool: SqlitePool,
}

impl SqliteCatalogRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl CatalogRepository for SqliteCatalogRepository {
    async fn categories(
        &self,
        tenant_id: TenantId,
        kind: CategoryKind,
    ) -> Result<Vec<Category>, DomainError> {
        let sql = format!(
            "SELECT id, tenant_id, parent_id, code, name, sort_order, active, created_at, updated_at FROM {} WHERE tenant_id=?1 ORDER BY sort_order, code, id",
            category_table(kind)
        );
        let rows = sqlx::query(AssertSqlSafe(sql))
            .bind(tenant_id.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        rows.iter()
            .map(|row| map_category(row, kind).map_err(DomainError::from))
            .collect()
    }

    async fn category(
        &self,
        tenant_id: TenantId,
        id: CategoryId,
    ) -> Result<Option<Category>, DomainError> {
        for kind in [
            CategoryKind::Product,
            CategoryKind::Partner,
            CategoryKind::Warehouse,
        ] {
            let sql = format!(
                "SELECT id, tenant_id, parent_id, code, name, sort_order, active, created_at, updated_at FROM {} WHERE tenant_id=?1 AND id=?2",
                category_table(kind)
            );
            if let Some(row) = sqlx::query(AssertSqlSafe(sql))
                .bind(tenant_id.to_string())
                .bind(id.to_string())
                .fetch_optional(&self.pool)
                .await
                .map_err(database_to_domain)?
            {
                return Ok(Some(map_category(&row, kind)?));
            }
        }
        Ok(None)
    }

    async fn units(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Vec<ProductUnit>, DomainError> {
        let rows = sqlx::query("SELECT id, tenant_id, product_id, name, factor_to_base, is_base, active, created_at, updated_at FROM product_units WHERE tenant_id=?1 AND product_id=?2 ORDER BY is_base DESC, name, id")
            .bind(tenant_id.to_string()).bind(product_id.to_string()).fetch_all(&self.pool).await.map_err(database_to_domain)?;
        rows.iter()
            .map(map_unit)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)
    }

    async fn unit(
        &self,
        tenant_id: TenantId,
        id: ProductUnitId,
    ) -> Result<Option<ProductUnit>, DomainError> {
        let row = sqlx::query("SELECT id, tenant_id, product_id, name, factor_to_base, is_base, active, created_at, updated_at FROM product_units WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string()).bind(id.to_string()).fetch_optional(&self.pool).await.map_err(database_to_domain)?;
        row.as_ref()
            .map(map_unit)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn barcodes(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Vec<ProductBarcode>, DomainError> {
        let rows = sqlx::query(
            "SELECT id, tenant_id, product_id, sku_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at FROM product_barcodes WHERE tenant_id=?1 AND product_id=?2 ORDER BY is_primary DESC, created_at, id",
        )
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        rows.iter()
            .map(|row| map_barcode(row).map_err(DomainError::from))
            .collect()
    }

    async fn barcode(
        &self,
        tenant_id: TenantId,
        id: ProductBarcodeId,
    ) -> Result<Option<ProductBarcode>, DomainError> {
        let row = sqlx::query(
            "SELECT id, tenant_id, product_id, sku_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at FROM product_barcodes WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref()
            .map(|row| map_barcode(row).map_err(DomainError::from))
            .transpose()
    }

    async fn active_barcode_by_code(
        &self,
        tenant_id: TenantId,
        code_value: &str,
    ) -> Result<Option<ProductBarcode>, DomainError> {
        let row = sqlx::query(
            "SELECT id, tenant_id, product_id, sku_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at FROM product_barcodes WHERE tenant_id=?1 AND code_value=?2 AND active=1 AND (valid_from IS NULL OR valid_from <= DATE('now')) AND (valid_to IS NULL OR valid_to >= DATE('now'))",
        )
        .bind(tenant_id.to_string())
        .bind(code_value)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref()
            .map(|row| map_barcode(row).map_err(DomainError::from))
            .transpose()
    }

    async fn barcode_by_code(
        &self,
        tenant_id: TenantId,
        code_value: &str,
    ) -> Result<Option<ProductBarcode>, DomainError> {
        let row = sqlx::query(
            "SELECT id, tenant_id, product_id, sku_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at FROM product_barcodes WHERE tenant_id=?1 AND code_value=?2",
        )
        .bind(tenant_id.to_string())
        .bind(code_value)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref()
            .map(|row| map_barcode(row).map_err(DomainError::from))
            .transpose()
    }

    async fn product_sku_binding(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Option<ProductSkuBinding>, DomainError> {
        let row = sqlx::query(
            "SELECT sku_id,created_at FROM product_sku_bindings WHERE tenant_id=?1 AND product_id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| {
            Ok(ProductSkuBinding {
                tenant_id,
                product_id,
                sku_id: uuid(&row, "sku_id")?.into(),
                created_at: datetime(&row, "created_at")?,
            })
        })
        .transpose()
    }

    async fn all_barcodes_with_sku(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<(ProductBarcode, String)>, DomainError> {
        let rows = sqlx::query(
            "SELECT pb.id, pb.tenant_id, pb.product_id, pb.sku_id, pb.code_type, pb.code_value, pb.is_primary, pb.active, pb.valid_from, pb.valid_to, pb.created_at, pb.updated_at, p.sku FROM product_barcodes pb JOIN products p ON p.id = pb.product_id WHERE pb.tenant_id=?1 ORDER BY p.sku, pb.is_primary DESC, pb.code_type, pb.code_value",
        )
        .bind(tenant_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        rows.iter()
            .map(|row| {
                let barcode = map_barcode(row).map_err(DomainError::from)?;
                let sku = text(row, "sku")?;
                Ok((barcode, sku))
            })
            .collect()
    }

    async fn alias(&self, tenant_id: TenantId, id: AliasId) -> Result<Option<Alias>, DomainError> {
        for kind in [
            NameOwnerKind::Product,
            NameOwnerKind::Partner,
            NameOwnerKind::Warehouse,
        ] {
            let table = naming_tables(kind);
            let goods_column = naming_goods_column(kind, "");
            let row = sqlx::query(AssertSqlSafe(format!(
                "SELECT id, tenant_id, owner_id, {goods_column}, alias_type, name, sort_order, source, active, historical_changed_at, changed_by, reason, created_at, updated_at FROM {table} WHERE tenant_id=?1 AND id=?2"
            )))
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(database_to_domain)?;
            if let Some(row) = row {
                return Ok(Some(map_alias(&row, kind).map_err(DomainError::from)?));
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
        let row = sqlx::query(AssertSqlSafe(format!(
            "SELECT id, tenant_id, owner_id, {goods_column}, alias_type, name, sort_order, source, active, historical_changed_at, changed_by, reason, created_at, updated_at FROM {table} WHERE tenant_id=?1 AND owner_id=?2 AND alias_type='name' AND sort_order=?3"
        )))
        .bind(tenant_id.to_string())
        .bind(owner_id.to_string())
        .bind(sort_order)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref()
            .map(|row| map_alias(row, owner_kind).map_err(DomainError::from))
            .transpose()
    }

    async fn display_alias(
        &self,
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: Uuid,
    ) -> Result<Option<Alias>, DomainError> {
        let table = naming_tables(owner_kind);
        let goods_column = naming_goods_column(owner_kind, "a");
        let row = sqlx::query(AssertSqlSafe(format!(
            "SELECT a.id, a.tenant_id, a.owner_id, {goods_column}, a.alias_type, a.name, a.sort_order, a.source, a.active, a.historical_changed_at, a.changed_by, a.reason, a.created_at, a.updated_at FROM name_display_preferences p JOIN {table} a ON a.tenant_id=p.tenant_id AND a.id=p.alias_id WHERE p.tenant_id=?1 AND p.owner_kind=?2 AND p.owner_id=?3 AND a.owner_id=?3 AND a.active AND a.alias_type='name'"
        )))
        .bind(tenant_id.to_string())
        .bind(owner_kind.as_str())
        .bind(owner_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref()
            .map(|row| map_alias(row, owner_kind).map_err(DomainError::from))
            .transpose()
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
        // 固定表名/列名来自内部白名单；过滤值全部 bind，不接受外部 SQL 片段。
        let mut count =
            QueryBuilder::<Sqlite>::new(format!("SELECT COUNT(*) FROM {table} WHERE tenant_id="));
        count.push_bind(tenant_id.to_string());
        if aggregate_goods {
            count.push(" AND EXISTS (SELECT 1 FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=");
            count.push_bind(tenant_id.to_string());
            count.push(" AND b.product_id=");
            count.push_bind(owner_id.to_string());
            count.push(" AND s.goods_id=");
            count.push_bind(goods_id.map(|id| id.to_string()));
            count.push(") AND (");
            count.push(goods_column.clone());
            count.push("=");
            count.push_bind(goods_id.map(|id| id.to_string()));
            count.push(" OR (");
            count.push(goods_column.clone());
            count.push(" IS NULL AND owner_id IN (SELECT b.product_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=");
            count.push_bind(tenant_id.to_string());
            count.push(" AND s.goods_id=");
            count.push_bind(goods_id.map(|id| id.to_string()));
            count.push(")))");
        } else {
            count.push(" AND owner_id=");
            count.push_bind(owner_id.to_string());
        }
        let total: i64 = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let mut query = QueryBuilder::<Sqlite>::new(format!(
            "SELECT id, tenant_id, owner_id, {goods_column}, alias_type, name, sort_order, source, active, historical_changed_at, changed_by, reason, created_at, updated_at FROM {table} WHERE tenant_id="
        ));
        query.push_bind(tenant_id.to_string());
        if aggregate_goods {
            query.push(" AND EXISTS (SELECT 1 FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=");
            query.push_bind(tenant_id.to_string());
            query.push(" AND b.product_id=");
            query.push_bind(owner_id.to_string());
            query.push(" AND s.goods_id=");
            query.push_bind(goods_id.map(|id| id.to_string()));
            query.push(") AND (");
            query.push(goods_column.clone());
            query.push("=");
            query.push_bind(goods_id.map(|id| id.to_string()));
            query.push(" OR (");
            query.push(goods_column.clone());
            query.push(" IS NULL AND owner_id IN (SELECT b.product_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=");
            query.push_bind(tenant_id.to_string());
            query.push(" AND s.goods_id=");
            query.push_bind(goods_id.map(|id| id.to_string()));
            query.push(")))");
        } else {
            query.push(" AND owner_id=");
            query.push_bind(owner_id.to_string());
        }
        query
            .push(" ORDER BY alias_type, sort_order, id LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(|row| map_alias(row, owner_kind))
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }

    async fn product_partner_link(
        &self,
        tenant_id: TenantId,
        id: ProductPartnerLinkId,
    ) -> Result<Option<ProductPartnerLink>, DomainError> {
        let row = sqlx::query("SELECT id, tenant_id, product_id, goods_id, partner_id, partner_role, product_name, product_code, active, created_at, updated_at FROM product_partner_links WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(database_to_domain)?;
        row.as_ref()
            .map(map_link)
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
        let mut count = QueryBuilder::<Sqlite>::new(
            "SELECT COUNT(*) FROM product_partner_links WHERE tenant_id=",
        );
        count.push_bind(tenant_id.to_string());
        if let Some(id) = product_id {
            count.push(" AND (product_id=").push_bind(id.to_string());
            count.push(" OR (goods_id IS NOT NULL AND goods_id=(SELECT s.goods_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=product_partner_links.tenant_id AND b.product_id=").push_bind(id.to_string()).push(")))");
        }
        if let Some(id) = partner_id {
            count.push(" AND partner_id=").push_bind(id.to_string());
        }
        if let Some(role) = role {
            count.push(" AND partner_role=").push_bind(role.as_str());
        }
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT id, tenant_id, product_id, goods_id, partner_id, partner_role, product_name, product_code, active, created_at, updated_at FROM product_partner_links WHERE tenant_id=",
        );
        query.push_bind(tenant_id.to_string());
        if let Some(id) = product_id {
            query.push(" AND (product_id=").push_bind(id.to_string());
            query.push(" OR (goods_id IS NOT NULL AND goods_id=(SELECT s.goods_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=product_partner_links.tenant_id AND b.product_id=").push_bind(id.to_string()).push(")))");
        }
        if let Some(id) = partner_id {
            query.push(" AND partner_id=").push_bind(id.to_string());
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
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(map_link)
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
        let row = sqlx::query("SELECT l.id, l.tenant_id, l.product_id, l.goods_id, l.partner_id, l.partner_role, l.product_name, l.product_code, l.active, l.created_at, l.updated_at FROM product_partner_links l WHERE l.tenant_id=?1 AND l.partner_role=?4 AND l.active=1 AND (l.partner_id=?3 OR l.partner_id IS NULL) AND (l.product_id=?2 OR (l.goods_id IS NOT NULL AND l.goods_id=(SELECT s.goods_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=?1 AND b.product_id=?2))) ORDER BY CASE WHEN l.product_id=?2 THEN 0 ELSE 1 END, CASE WHEN l.partner_id IS NULL THEN 1 ELSE 0 END, l.created_at ASC LIMIT 1")
            .bind(tenant_id.to_string()).bind(product_id.to_string()).bind(partner_id.to_string()).bind(role.as_str()).fetch_optional(&self.pool).await.map_err(database_to_domain)?;
        row.as_ref()
            .map(map_link)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn search_products(
        &self,
        tenant_id: TenantId,
        query_value: &CatalogQuery,
        pagination: Pagination,
    ) -> Result<Page<Product>, DomainError> {
        let columns = "p.id, p.tenant_id, p.sku, p.name, p.specification, p.unit, p.base_unit_id, p.category_id, p.purchase_allowed, p.sales_allowed, p.production_consumable, p.manufactured, p.unit_group_id, p.reference_purchase_price, p.reference_sale_price, p.minimum_stock, p.maximum_stock, p.track_inventory, p.allow_negative_stock, p.tax_rate, p.note, p.active, p.created_at, p.updated_at, p.image_url";
        let mut count =
            QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM products p WHERE p.tenant_id=");
        count.push_bind(tenant_id.to_string());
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
        let mut query = QueryBuilder::<Sqlite>::new(format!(
            "SELECT {columns} FROM products p WHERE p.tenant_id="
        ));
        query.push_bind(tenant_id.to_string());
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
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(map_product)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }

    async fn search_partners(
        &self,
        tenant_id: TenantId,
        query_value: &CatalogQuery,
        pagination: Pagination,
    ) -> Result<Page<Partner>, DomainError> {
        let columns = "p.id, p.tenant_id, p.kind, p.is_supplier, p.is_customer, p.category_id, p.address, p.taxpayer_type, p.tax_number, p.invoice_address, p.invoice_phone, p.bank_account, p.credit_limit, p.payment_term_days, p.region_id, p.note, p.code, p.name, p.contact_name, p.phone, p.active, p.created_at, p.updated_at";
        let mut count =
            QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM partners p WHERE p.tenant_id=");
        count.push_bind(tenant_id.to_string());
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
                    "p.is_supplier=1"
                } else {
                    "p.is_customer=1"
                });
            }
            count.push(")");
        }
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let mut query = QueryBuilder::<Sqlite>::new(format!(
            "SELECT {columns} FROM partners p WHERE p.tenant_id="
        ));
        query.push_bind(tenant_id.to_string());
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
                    "p.is_supplier=1"
                } else {
                    "p.is_customer=1"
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
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(map_partner)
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
        let columns = "p.id, p.tenant_id, p.code, p.name, p.address, p.category_id, p.warehouse_type, p.manager_id, p.counts_for_availability, p.note, p.active, p.created_at, p.updated_at";
        let mut count =
            QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM warehouses p WHERE p.tenant_id=");
        count.push_bind(tenant_id.to_string());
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
        let mut query = QueryBuilder::<Sqlite>::new(format!(
            "SELECT {columns} FROM warehouses p WHERE p.tenant_id="
        ));
        query.push_bind(tenant_id.to_string());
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
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(map_warehouse)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }
}
