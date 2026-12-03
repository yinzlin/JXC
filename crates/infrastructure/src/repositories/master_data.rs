use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{FromRow, Postgres, QueryBuilder};
use uuid::Uuid;

use jxc_domain::*;

use crate::error::{InfraError, database_to_domain};

#[derive(Debug, FromRow)]
pub(crate) struct ProductRow {
    id: Uuid,
    tenant_id: Uuid,
    sku: String,
    name: String,
    specification: Option<String>,
    image_url: Option<String>,
    unit: String,
    base_unit_id: Uuid,
    category_id: Option<Uuid>,
    purchase_allowed: bool,
    sales_allowed: bool,
    production_consumable: bool,
    manufactured: bool,
    unit_group_id: Option<Uuid>,
    reference_purchase_price: Option<Decimal>,
    reference_sale_price: Option<Decimal>,
    minimum_stock: Option<Decimal>,
    maximum_stock: Option<Decimal>,
    track_inventory: bool,
    allow_negative_stock: bool,
    tax_rate: Decimal,
    note: Option<String>,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<ProductRow> for Product {
    fn from(row: ProductRow) -> Self {
        Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            sku: row.sku,
            name: row.name,
            specification: row.specification,
            image_url: row.image_url,
            unit: row.unit,
            base_unit_id: row.base_unit_id.into(),
            category_id: row.category_id.map(Into::into),
            attributes: ProductAttributes {
                purchase_allowed: row.purchase_allowed,
                sales_allowed: row.sales_allowed,
                production_consumable: row.production_consumable,
                manufactured: row.manufactured,
                unit_group_id: row.unit_group_id.map(Into::into),
                reference_purchase_price: row.reference_purchase_price,
                reference_sale_price: row.reference_sale_price,
                minimum_stock: row.minimum_stock,
                maximum_stock: row.maximum_stock,
                track_inventory: row.track_inventory,
                allow_negative_stock: row.allow_negative_stock,
                tax_rate: row.tax_rate,
                note: row.note,
            },
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct WarehouseRow {
    id: Uuid,
    tenant_id: Uuid,
    code: String,
    name: String,
    address: Option<String>,
    category_id: Option<Uuid>,
    warehouse_type: String,
    manager_id: Option<Uuid>,
    counts_for_availability: bool,
    note: Option<String>,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<WarehouseRow> for Warehouse {
    fn from(row: WarehouseRow) -> Self {
        Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            code: row.code,
            name: row.name,
            address: row.address,
            category_id: row.category_id.map(Into::into),
            attributes: WarehouseAttributes {
                warehouse_type: row.warehouse_type,
                manager_id: row.manager_id.map(Into::into),
                counts_for_availability: row.counts_for_availability,
                note: row.note,
            },
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct PartnerRow {
    id: Uuid,
    tenant_id: Uuid,
    kind: String,
    is_supplier: bool,
    is_customer: bool,
    category_id: Option<Uuid>,
    address: Option<String>,
    taxpayer_type: Option<String>,
    tax_number: Option<String>,
    invoice_address: Option<String>,
    invoice_phone: Option<String>,
    bank_account: Option<String>,
    credit_limit: Option<Decimal>,
    payment_term_days: i32,
    region_id: Option<Uuid>,
    note: Option<String>,
    code: String,
    name: String,
    contact_name: Option<String>,
    phone: Option<String>,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<PartnerRow> for Partner {
    type Error = InfraError;

    fn try_from(row: PartnerRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            kind: crate::mapping::parse_partner_kind(&row.kind)?,
            roles: [
                row.is_supplier.then_some(PartnerRole::Supplier),
                row.is_customer.then_some(PartnerRole::Customer),
            ]
            .into_iter()
            .flatten()
            .collect(),
            category_id: row.category_id.map(Into::into),
            attributes: PartnerAttributes {
                address: row.address,
                taxpayer_type: row.taxpayer_type,
                tax_number: row.tax_number,
                invoice_address: row.invoice_address,
                invoice_phone: row.invoice_phone,
                bank_account: row.bank_account,
                credit_limit: row.credit_limit,
                payment_term_days: row.payment_term_days,
                region_id: row.region_id.map(Into::into),
                note: row.note,
            },
            code: row.code,
            name: row.name,
            contact_name: row.contact_name,
            phone: row.phone,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

pub struct PgProductRepository {
    pool: sqlx::PgPool,
}

impl PgProductRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ProductRepository for PgProductRepository {
    async fn create(&self, product: &Product) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(database_to_domain)?;
        sqlx::query(
            r#"INSERT INTO products
                (id, tenant_id, sku, name, specification, unit, base_unit_id, category_id,
                 purchase_allowed, sales_allowed, production_consumable, manufactured, unit_group_id,
                 reference_purchase_price, reference_sale_price, minimum_stock, maximum_stock,
                 track_inventory, allow_negative_stock, tax_rate, note, active, created_at, updated_at, image_url)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25)"#,
        )
        .bind(product.id.as_uuid())
        .bind(product.tenant_id.as_uuid())
        .bind(&product.sku)
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(product.base_unit_id.as_uuid())
        .bind(product.category_id.map(|id| id.as_uuid()))
        .bind(product.attributes.purchase_allowed)
        .bind(product.attributes.sales_allowed)
        .bind(product.attributes.production_consumable)
        .bind(product.attributes.manufactured)
        .bind(product.attributes.unit_group_id.map(|id| id.as_uuid()))
        .bind(product.attributes.reference_purchase_price)
        .bind(product.attributes.reference_sale_price)
        .bind(product.attributes.minimum_stock)
        .bind(product.attributes.maximum_stock)
        .bind(product.attributes.track_inventory)
        .bind(product.attributes.allow_negative_stock)
        .bind(product.attributes.tax_rate)
        .bind(&product.attributes.note)
        .bind(product.active)
        .bind(product.created_at)
        .bind(product.updated_at)
        .bind(&product.image_url)
        .execute(&mut *tx)
        .await
        .map_err(database_to_domain)?;
        sqlx::query(
            "INSERT INTO product_units (id, tenant_id, product_id, name, factor_to_base, is_base, active, created_at, updated_at) VALUES ($1,$2,$3,$4,1,TRUE,TRUE,$5,$6)",
        )
        .bind(product.base_unit_id.as_uuid())
        .bind(product.tenant_id.as_uuid())
        .bind(product.id.as_uuid())
        .bind(&product.unit)
        .bind(product.created_at)
        .bind(product.updated_at)
        .execute(&mut *tx)
        .await
        .map_err(database_to_domain)?;
        tx.commit().await.map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, product: &Product) -> Result<(), DomainError> {
        let result = sqlx::query(
            r#"UPDATE products
               SET name=$3, specification=$4, unit=$5, active=$6, category_id=$7,
                   purchase_allowed=$8, sales_allowed=$9, production_consumable=$10, manufactured=$11,
                   unit_group_id=$12, reference_purchase_price=$13, reference_sale_price=$14,
                   minimum_stock=$15, maximum_stock=$16, track_inventory=$17, allow_negative_stock=$18,
                   tax_rate=$19, note=$20, updated_at=$21, image_url=$22
               WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(product.tenant_id.as_uuid())
        .bind(product.id.as_uuid())
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(product.active)
        .bind(product.category_id.map(|id| id.as_uuid()))
        .bind(product.attributes.purchase_allowed)
        .bind(product.attributes.sales_allowed)
        .bind(product.attributes.production_consumable)
        .bind(product.attributes.manufactured)
        .bind(product.attributes.unit_group_id.map(|id| id.as_uuid()))
        .bind(product.attributes.reference_purchase_price)
        .bind(product.attributes.reference_sale_price)
        .bind(product.attributes.minimum_stock)
        .bind(product.attributes.maximum_stock)
        .bind(product.attributes.track_inventory)
        .bind(product.attributes.allow_negative_stock)
        .bind(product.attributes.tax_rate)
        .bind(&product.attributes.note)
        .bind(product.updated_at)
        .bind(&product.image_url)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("商品不存在"));
        }
        sqlx::query(
            "UPDATE product_units SET name=$3, updated_at=$4 WHERE tenant_id=$1 AND id=$2 AND is_base",
        )
        .bind(product.tenant_id.as_uuid())
        .bind(product.base_unit_id.as_uuid())
        .bind(&product.unit)
        .bind(product.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: ProductId,
    ) -> Result<Option<Product>, DomainError> {
        let row = sqlx::query_as::<_, ProductRow>(
            r#"SELECT id, tenant_id, sku, name, specification, unit, base_unit_id, category_id, purchase_allowed, sales_allowed, production_consumable, manufactured, unit_group_id, reference_purchase_price, reference_sale_price, minimum_stock, maximum_stock, track_inventory, allow_negative_stock, tax_rate, note, active, created_at, updated_at, image_url
               FROM products WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(row.map(Into::into))
    }

    async fn find_by_sku(
        &self,
        tenant_id: TenantId,
        sku: &str,
    ) -> Result<Option<Product>, DomainError> {
        let row = sqlx::query_as::<_, ProductRow>(
            r#"SELECT id, tenant_id, sku, name, specification, unit, base_unit_id, category_id, purchase_allowed, sales_allowed, production_consumable, manufactured, unit_group_id, reference_purchase_price, reference_sale_price, minimum_stock, maximum_stock, track_inventory, allow_negative_stock, tax_rate, note, active, created_at, updated_at, image_url
               FROM products WHERE tenant_id=$1 AND sku=$2"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(sku)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(row.map(Into::into))
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        keyword: Option<&str>,
        pagination: Pagination,
    ) -> Result<Page<Product>, DomainError> {
        let mut count_query =
            QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM products WHERE tenant_id = ");
        count_query.push_bind(tenant_id.as_uuid());
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            count_query
                .push(" AND (sku ILIKE ")
                .push_bind(pattern.clone())
                .push(" OR name ILIKE ")
                .push_bind(pattern)
                .push(")");
        }
        let total: i64 = count_query
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT id, tenant_id, sku, name, specification, unit, base_unit_id, category_id, purchase_allowed, sales_allowed, production_consumable, manufactured, unit_group_id, reference_purchase_price, reference_sale_price, minimum_stock, maximum_stock, track_inventory, allow_negative_stock, tax_rate, note, active, created_at, updated_at, image_url FROM products WHERE tenant_id = ",
        );
        query.push_bind(tenant_id.as_uuid());
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            query
                .push(" AND (sku ILIKE ")
                .push_bind(pattern.clone())
                .push(" OR name ILIKE ")
                .push_bind(pattern)
                .push(")");
        }
        query
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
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
}

pub struct PgWarehouseRepository {
    pool: sqlx::PgPool,
}

impl PgWarehouseRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl WarehouseRepository for PgWarehouseRepository {
    async fn create(&self, warehouse: &Warehouse) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO warehouses
                (id, tenant_id, code, name, address, category_id, warehouse_type, manager_id,
                 counts_for_availability, note, active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)"#,
        )
        .bind(warehouse.id.as_uuid())
        .bind(warehouse.tenant_id.as_uuid())
        .bind(&warehouse.code)
        .bind(&warehouse.name)
        .bind(&warehouse.address)
        .bind(warehouse.category_id.map(|id| id.as_uuid()))
        .bind(&warehouse.attributes.warehouse_type)
        .bind(warehouse.attributes.manager_id.map(|id| id.as_uuid()))
        .bind(warehouse.attributes.counts_for_availability)
        .bind(&warehouse.attributes.note)
        .bind(warehouse.active)
        .bind(warehouse.created_at)
        .bind(warehouse.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, warehouse: &Warehouse) -> Result<(), DomainError> {
        let result = sqlx::query(
            r#"UPDATE warehouses SET name=$3, address=$4, active=$5, category_id=$6,
               warehouse_type=$7, manager_id=$8, counts_for_availability=$9, note=$10, updated_at=$11
               WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(warehouse.tenant_id.as_uuid())
        .bind(warehouse.id.as_uuid())
        .bind(&warehouse.name)
        .bind(&warehouse.address)
        .bind(warehouse.active)
        .bind(warehouse.category_id.map(|id| id.as_uuid()))
        .bind(&warehouse.attributes.warehouse_type)
        .bind(warehouse.attributes.manager_id.map(|id| id.as_uuid()))
        .bind(warehouse.attributes.counts_for_availability)
        .bind(&warehouse.attributes.note)
        .bind(warehouse.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("仓库不存在"));
        }
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: WarehouseId,
    ) -> Result<Option<Warehouse>, DomainError> {
        let row = sqlx::query_as::<_, WarehouseRow>(
            r#"SELECT id, tenant_id, code, name, address, category_id, warehouse_type, manager_id, counts_for_availability, note, active, created_at, updated_at
               FROM warehouses WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(row.map(Into::into))
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        keyword: Option<&str>,
        pagination: Pagination,
    ) -> Result<Page<Warehouse>, DomainError> {
        let mut count_query =
            QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM warehouses WHERE tenant_id = ");
        count_query.push_bind(tenant_id.as_uuid());
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            count_query
                .push(" AND (code ILIKE ")
                .push_bind(pattern.clone())
                .push(" OR name ILIKE ")
                .push_bind(pattern)
                .push(")");
        }
        let total: i64 = count_query
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT id, tenant_id, code, name, address, category_id, warehouse_type, manager_id, counts_for_availability, note, active, created_at, updated_at FROM warehouses WHERE tenant_id = ",
        );
        query.push_bind(tenant_id.as_uuid());
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            query
                .push(" AND (code ILIKE ")
                .push_bind(pattern.clone())
                .push(" OR name ILIKE ")
                .push_bind(pattern)
                .push(")");
        }
        query
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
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

pub struct PgPartnerRepository {
    pool: sqlx::PgPool,
}

impl PgPartnerRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PartnerRepository for PgPartnerRepository {
    async fn create(&self, partner: &Partner) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO partners
                (id, tenant_id, kind, is_supplier, is_customer, category_id, address, taxpayer_type,
                 tax_number, invoice_address, invoice_phone, bank_account, credit_limit,
                 payment_term_days, region_id, note, code, name, contact_name, phone, active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23)"#,
        )
        .bind(partner.id.as_uuid())
        .bind(partner.tenant_id.as_uuid())
        .bind(partner.kind.as_str())
        .bind(partner.roles.contains(&PartnerRole::Supplier))
        .bind(partner.roles.contains(&PartnerRole::Customer))
        .bind(partner.category_id.map(|id| id.as_uuid()))
        .bind(&partner.attributes.address)
        .bind(&partner.attributes.taxpayer_type)
        .bind(&partner.attributes.tax_number)
        .bind(&partner.attributes.invoice_address)
        .bind(&partner.attributes.invoice_phone)
        .bind(&partner.attributes.bank_account)
        .bind(partner.attributes.credit_limit)
        .bind(partner.attributes.payment_term_days)
        .bind(partner.attributes.region_id.map(|id| id.as_uuid()))
        .bind(&partner.attributes.note)
        .bind(&partner.code)
        .bind(&partner.name)
        .bind(&partner.contact_name)
        .bind(&partner.phone)
        .bind(partner.active)
        .bind(partner.created_at)
        .bind(partner.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, partner: &Partner) -> Result<(), DomainError> {
        let result = sqlx::query(
            r#"UPDATE partners SET name=$3, contact_name=$4, phone=$5, active=$6,
               is_supplier=$7, is_customer=$8, kind=$9, category_id=$10, address=$11,
               taxpayer_type=$12, tax_number=$13, invoice_address=$14, invoice_phone=$15,
               bank_account=$16, credit_limit=$17, payment_term_days=$18, region_id=$19,
               note=$20, updated_at=$21 WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(partner.tenant_id.as_uuid())
        .bind(partner.id.as_uuid())
        .bind(&partner.name)
        .bind(&partner.contact_name)
        .bind(&partner.phone)
        .bind(partner.active)
        .bind(partner.category_id.map(|id| id.as_uuid()))
        .bind(partner.kind.as_str())
        .bind(partner.roles.contains(&PartnerRole::Supplier))
        .bind(partner.roles.contains(&PartnerRole::Customer))
        .bind(&partner.attributes.address)
        .bind(&partner.attributes.taxpayer_type)
        .bind(&partner.attributes.tax_number)
        .bind(&partner.attributes.invoice_address)
        .bind(&partner.attributes.invoice_phone)
        .bind(&partner.attributes.bank_account)
        .bind(partner.attributes.credit_limit)
        .bind(partner.attributes.payment_term_days)
        .bind(partner.attributes.region_id.map(|id| id.as_uuid()))
        .bind(&partner.attributes.note)
        .bind(partner.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("往来单位不存在"));
        }
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: PartnerId,
    ) -> Result<Option<Partner>, DomainError> {
        let row = sqlx::query_as::<_, PartnerRow>(
            r#"SELECT id, tenant_id, kind, is_supplier, is_customer, category_id, address, taxpayer_type, tax_number, invoice_address, invoice_phone, bank_account, credit_limit, payment_term_days, region_id, note, code, name, contact_name, phone, active, created_at, updated_at
               FROM partners WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| row.try_into().map_err(DomainError::from))
            .transpose()
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        kind: Option<PartnerKind>,
        keyword: Option<&str>,
        pagination: Pagination,
    ) -> Result<Page<Partner>, DomainError> {
        let mut count_query =
            QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM partners WHERE tenant_id = ");
        count_query.push_bind(tenant_id.as_uuid());
        if let Some(kind) = kind {
            count_query.push(" AND kind = ").push_bind(kind.as_str());
        }
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            count_query
                .push(" AND (code ILIKE ")
                .push_bind(pattern.clone())
                .push(" OR name ILIKE ")
                .push_bind(pattern)
                .push(")");
        }
        let total: i64 = count_query
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT id, tenant_id, kind, is_supplier, is_customer, category_id, address, taxpayer_type, tax_number, invoice_address, invoice_phone, bank_account, credit_limit, payment_term_days, region_id, note, code, name, contact_name, phone, active, created_at, updated_at FROM partners WHERE tenant_id = ",
        );
        query.push_bind(tenant_id.as_uuid());
        if let Some(kind) = kind {
            query.push(" AND kind = ").push_bind(kind.as_str());
        }
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            query
                .push(" AND (code ILIKE ")
                .push_bind(pattern.clone())
                .push(" OR name ILIKE ")
                .push_bind(pattern)
                .push(")");
        }
        query
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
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
            .map(TryInto::try_into)
            .collect::<Result<Vec<Partner>, InfraError>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }
}
