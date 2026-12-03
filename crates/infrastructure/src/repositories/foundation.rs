use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

use jxc_domain::*;

use crate::error::database_to_domain;

#[derive(Debug, FromRow)]
pub(crate) struct CompanyRow {
    pub id: Uuid,
    name: String,
    short_name: Option<String>,
    unified_social_credit_code: Option<String>,
    contact_name: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    address: Option<String>,
    invoice_title: Option<String>,
    tax_number: Option<String>,
    invoice_address: Option<String>,
    invoice_phone: Option<String>,
    invoice_email: Option<String>,
    bank_name: Option<String>,
    bank_account_name: Option<String>,
    bank_account_no: Option<String>,
    remark: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<CompanyRow> for CompanyProfile {
    fn from(row: CompanyRow) -> Self {
        Self {
            tenant_id: row.id.into(),
            name: row.name,
            short_name: row.short_name,
            unified_social_credit_code: row.unified_social_credit_code,
            contact_name: row.contact_name,
            phone: row.phone,
            email: row.email,
            address: row.address,
            invoice_title: row.invoice_title,
            tax_number: row.tax_number,
            invoice_address: row.invoice_address,
            invoice_phone: row.invoice_phone,
            invoice_email: row.invoice_email,
            bank_name: row.bank_name,
            bank_account_name: row.bank_account_name,
            bank_account_no: row.bank_account_no,
            remark: row.remark,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct DepartmentRow {
    id: Uuid,
    tenant_id: Uuid,
    parent_id: Option<Uuid>,
    code: String,
    name: String,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<DepartmentRow> for Department {
    fn from(row: DepartmentRow) -> Self {
        Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            parent_id: row.parent_id.map(Into::into),
            code: row.code,
            name: row.name,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct EmployeeRow {
    id: Uuid,
    tenant_id: Uuid,
    department_id: Option<Uuid>,
    code: String,
    name: String,
    roles: Value,
    phone: Option<String>,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<EmployeeRow> for Employee {
    type Error = DomainError;
    fn try_from(row: EmployeeRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            department_id: row.department_id.map(Into::into),
            code: row.code,
            name: row.name,
            roles: serde_json::from_value(row.roles)
                .map_err(|error| DomainError::validation(error.to_string()))?,
            phone: row.phone,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct UnitGroupRow {
    pub(crate) id: Uuid,
    tenant_id: Uuid,
    code: String,
    name: String,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<UnitGroupRow> for UnitGroup {
    fn from(row: UnitGroupRow) -> Self {
        Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            code: row.code,
            name: row.name,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct UnitGroupUnitRow {
    id: Uuid,
    unit_group_id: Uuid,
    name: String,
    factor_to_base: Decimal,
    is_base: bool,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<UnitGroupUnitRow> for UnitGroupUnit {
    fn from(row: UnitGroupUnitRow) -> Self {
        Self {
            id: row.id,
            unit_group_id: row.unit_group_id.into(),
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
pub(crate) struct DictionaryEntryRow {
    id: Uuid,
    tenant_id: Uuid,
    dictionary_type: String,
    code: String,
    name: String,
    sort_order: i32,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<DictionaryEntryRow> for DictionaryEntry {
    type Error = DomainError;
    fn try_from(row: DictionaryEntryRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            dictionary_type: DictionaryType::parse(&row.dictionary_type)?,
            code: row.code,
            name: row.name,
            sort_order: row.sort_order,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct SystemSettingRow {
    id: Uuid,
    tenant_id: Uuid,
    setting_key: String,
    value_json: Value,
    description: Option<String>,
    updated_by: Option<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<SystemSettingRow> for SystemSetting {
    fn from(row: SystemSettingRow) -> Self {
        Self {
            id: row.id,
            tenant_id: row.tenant_id.into(),
            setting_key: row.setting_key,
            value: row.value_json,
            description: row.description,
            updated_by: row.updated_by.map(Into::into),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct FoodProductProfileRow {
    id: Uuid,
    tenant_id: Uuid,
    product_id: Uuid,
    shelf_life_days: Option<i32>,
    track_batch: bool,
    track_expiry: bool,
    require_origin: bool,
    require_quarantine: bool,
    storage_condition: Option<String>,
    origin: Option<String>,
    allergens: Option<String>,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<FoodProductProfileRow> for FoodProductProfile {
    fn from(row: FoodProductProfileRow) -> Self {
        Self {
            id: row.id,
            tenant_id: row.tenant_id.into(),
            product_id: row.product_id.into(),
            shelf_life_days: row.shelf_life_days,
            capabilities: FoodCapabilities {
                track_batch: row.track_batch,
                track_expiry: row.track_expiry,
                require_origin: row.require_origin,
                require_quarantine: row.require_quarantine,
            },
            storage_condition: row.storage_condition,
            origin: row.origin,
            allergens: row.allergens,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

pub struct PgFoundationRepository {
    pool: sqlx::PgPool,
}

impl PgFoundationRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl FoundationRepository for PgFoundationRepository {
    async fn company(&self, tenant_id: TenantId) -> Result<Option<CompanyProfile>, DomainError> {
        Ok(sqlx::query_as::<_, CompanyRow>(
            "SELECT tenant_id AS id, name, short_name, unified_social_credit_code, contact_name, phone, email, address, invoice_title, tax_number, invoice_address, invoice_phone, invoice_email, bank_name, bank_account_name, bank_account_no, remark, created_at, updated_at FROM company_profiles WHERE tenant_id=$1",
        )
        .bind(tenant_id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?
        .map(Into::into))
    }

    async fn departments(&self, tenant_id: TenantId) -> Result<Vec<Department>, DomainError> {
        Ok(sqlx::query_as::<_, DepartmentRow>(
            "SELECT id, tenant_id, parent_id, code, name, active, created_at, updated_at FROM departments WHERE tenant_id=$1 ORDER BY code, id",
        )
        .bind(tenant_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?
        .into_iter()
        .map(Into::into)
        .collect())
    }

    async fn department(
        &self,
        tenant_id: TenantId,
        id: DepartmentId,
    ) -> Result<Option<Department>, DomainError> {
        Ok(sqlx::query_as::<_, DepartmentRow>(
            "SELECT id, tenant_id, parent_id, code, name, active, created_at, updated_at FROM departments WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid()).bind(id.as_uuid())
        .fetch_optional(&self.pool).await.map_err(database_to_domain)?
        .map(Into::into))
    }

    async fn employees(&self, tenant_id: TenantId) -> Result<Vec<Employee>, DomainError> {
        sqlx::query_as::<_, EmployeeRow>(
            "SELECT id, tenant_id, department_id, code, name, roles, phone, active, created_at, updated_at FROM employees WHERE tenant_id=$1 ORDER BY code, id",
        )
        .bind(tenant_id.as_uuid()).fetch_all(&self.pool).await.map_err(database_to_domain)?
        .into_iter().map(TryFrom::try_from).collect()
    }

    async fn employee(
        &self,
        tenant_id: TenantId,
        id: EmployeeId,
    ) -> Result<Option<Employee>, DomainError> {
        sqlx::query_as::<_, EmployeeRow>(
            "SELECT id, tenant_id, department_id, code, name, roles, phone, active, created_at, updated_at FROM employees WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid()).bind(id.as_uuid())
        .fetch_optional(&self.pool).await.map_err(database_to_domain)?
        .map(TryFrom::try_from).transpose()
    }

    async fn unit_groups(&self, tenant_id: TenantId) -> Result<Vec<UnitGroup>, DomainError> {
        Ok(sqlx::query_as::<_, UnitGroupRow>(
            "SELECT id, tenant_id, code, name, active, created_at, updated_at FROM unit_groups WHERE tenant_id=$1 ORDER BY code, id",
        )
        .bind(tenant_id.as_uuid()).fetch_all(&self.pool).await.map_err(database_to_domain)?
        .into_iter().map(Into::into).collect())
    }

    async fn unit_group(
        &self,
        tenant_id: TenantId,
        id: UnitGroupId,
    ) -> Result<Option<UnitGroup>, DomainError> {
        Ok(sqlx::query_as::<_, UnitGroupRow>(
            "SELECT id, tenant_id, code, name, active, created_at, updated_at FROM unit_groups WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid()).bind(id.as_uuid())
        .fetch_optional(&self.pool).await.map_err(database_to_domain)?
        .map(Into::into))
    }

    async fn unit_group_units(
        &self,
        tenant_id: TenantId,
        unit_group_id: UnitGroupId,
    ) -> Result<Vec<UnitGroupUnit>, DomainError> {
        Ok(sqlx::query_as::<_, UnitGroupUnitRow>(
            "SELECT id, unit_group_id, name, factor_to_base, is_base, active, created_at, updated_at FROM unit_group_units WHERE tenant_id=$1 AND unit_group_id=$2 ORDER BY is_base DESC, name, id",
        )
        .bind(tenant_id.as_uuid()).bind(unit_group_id.as_uuid())
        .fetch_all(&self.pool).await.map_err(database_to_domain)?
        .into_iter().map(Into::into).collect())
    }

    async fn dictionary_entries(
        &self,
        tenant_id: TenantId,
        dictionary_type: Option<DictionaryType>,
    ) -> Result<Vec<DictionaryEntry>, DomainError> {
        let mut query = sqlx::QueryBuilder::<sqlx::Postgres>::new(
            "SELECT id, tenant_id, dictionary_type, code, name, sort_order, active, created_at, updated_at FROM dictionary_entries WHERE tenant_id=",
        );
        query.push_bind(tenant_id.as_uuid());
        if let Some(kind) = dictionary_type {
            query.push(" AND dictionary_type=").push_bind(kind.as_str());
        }
        query.push(" ORDER BY dictionary_type, sort_order, code, id");
        query
            .build_query_as::<DictionaryEntryRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?
            .into_iter()
            .map(TryFrom::try_from)
            .collect()
    }

    async fn dictionary_entry(
        &self,
        tenant_id: TenantId,
        id: DictionaryEntryId,
    ) -> Result<Option<DictionaryEntry>, DomainError> {
        sqlx::query_as::<_, DictionaryEntryRow>(
            "SELECT id, tenant_id, dictionary_type, code, name, sort_order, active, created_at, updated_at FROM dictionary_entries WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid()).bind(id.as_uuid())
        .fetch_optional(&self.pool).await.map_err(database_to_domain)?
        .map(TryFrom::try_from).transpose()
    }

    async fn settings(&self, tenant_id: TenantId) -> Result<Vec<SystemSetting>, DomainError> {
        Ok(sqlx::query_as::<_, SystemSettingRow>(
            "SELECT id, tenant_id, setting_key, value_json, description, updated_by, created_at, updated_at FROM system_settings WHERE tenant_id=$1 ORDER BY setting_key",
        )
        .bind(tenant_id.as_uuid()).fetch_all(&self.pool).await.map_err(database_to_domain)?
        .into_iter().map(Into::into).collect())
    }

    async fn food_product_profiles(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<FoodProductProfile>, DomainError> {
        Ok(sqlx::query_as::<_, FoodProductProfileRow>(
            "SELECT id, tenant_id, product_id, shelf_life_days, track_batch, track_expiry, require_origin, require_quarantine, storage_condition, origin, allergens, active, created_at, updated_at FROM food_product_profiles WHERE tenant_id=$1 ORDER BY product_id, id",
        )
        .bind(tenant_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?
        .into_iter()
        .map(Into::into)
        .collect())
    }

    async fn food_product_profile(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Option<FoodProductProfile>, DomainError> {
        Ok(sqlx::query_as::<_, FoodProductProfileRow>(
            "SELECT id, tenant_id, product_id, shelf_life_days, track_batch, track_expiry, require_origin, require_quarantine, storage_condition, origin, allergens, active, created_at, updated_at FROM food_product_profiles WHERE tenant_id=$1 AND product_id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?
        .map(Into::into))
    }
}
