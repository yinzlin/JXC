use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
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
    unit: String,
    active: bool,
    metadata: Value,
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
            unit: row.unit,
            active: row.active,
            metadata: row.metadata,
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
        sqlx::query(
            r#"INSERT INTO products
                (id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)"#,
        )
        .bind(product.id.as_uuid())
        .bind(product.tenant_id.as_uuid())
        .bind(&product.sku)
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(product.active)
        .bind(&product.metadata)
        .bind(product.created_at)
        .bind(product.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, product: &Product) -> Result<(), DomainError> {
        let result = sqlx::query(
            r#"UPDATE products
               SET name=$3, specification=$4, unit=$5, active=$6, metadata=$7, updated_at=$8
               WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(product.tenant_id.as_uuid())
        .bind(product.id.as_uuid())
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(product.active)
        .bind(&product.metadata)
        .bind(product.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("商品不存在"));
        }
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: ProductId,
    ) -> Result<Option<Product>, DomainError> {
        let row = sqlx::query_as::<_, ProductRow>(
            r#"SELECT id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at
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
            r#"SELECT id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at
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
            "SELECT id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at FROM products WHERE tenant_id = ",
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
            r#"INSERT INTO warehouses (id, tenant_id, code, name, address, active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8)"#,
        )
        .bind(warehouse.id.as_uuid())
        .bind(warehouse.tenant_id.as_uuid())
        .bind(&warehouse.code)
        .bind(&warehouse.name)
        .bind(&warehouse.address)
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
            r#"UPDATE warehouses SET name=$3, address=$4, active=$5, updated_at=$6
               WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(warehouse.tenant_id.as_uuid())
        .bind(warehouse.id.as_uuid())
        .bind(&warehouse.name)
        .bind(&warehouse.address)
        .bind(warehouse.active)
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
            r#"SELECT id, tenant_id, code, name, address, active, created_at, updated_at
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
            "SELECT id, tenant_id, code, name, address, active, created_at, updated_at FROM warehouses WHERE tenant_id = ",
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
                (id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)"#,
        )
        .bind(partner.id.as_uuid())
        .bind(partner.tenant_id.as_uuid())
        .bind(partner.kind.as_str())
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
            r#"UPDATE partners SET name=$3, contact_name=$4, phone=$5, active=$6, updated_at=$7
               WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(partner.tenant_id.as_uuid())
        .bind(partner.id.as_uuid())
        .bind(&partner.name)
        .bind(&partner.contact_name)
        .bind(&partner.phone)
        .bind(partner.active)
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
            r#"SELECT id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at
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
            "SELECT id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at FROM partners WHERE tenant_id = ",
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
