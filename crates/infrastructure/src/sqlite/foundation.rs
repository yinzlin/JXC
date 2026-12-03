use async_trait::async_trait;
use sqlx::{Row, SqlitePool};

use jxc_domain::*;

use crate::{
    error::{InfraError, database_to_domain},
    sqlite::support::{boolean, datetime, integer, json, optional_text, optional_uuid, text, uuid},
};

pub(crate) fn map_company(row: &sqlx::sqlite::SqliteRow) -> Result<CompanyProfile, InfraError> {
    Ok(CompanyProfile {
        tenant_id: uuid(row, "tenant_id")?.into(),
        name: text(row, "name")?,
        short_name: optional_text(row, "short_name")?,
        unified_social_credit_code: optional_text(row, "unified_social_credit_code")?,
        contact_name: optional_text(row, "contact_name")?,
        phone: optional_text(row, "phone")?,
        email: optional_text(row, "email")?,
        address: optional_text(row, "address")?,
        invoice_title: optional_text(row, "invoice_title")?,
        tax_number: optional_text(row, "tax_number")?,
        invoice_address: optional_text(row, "invoice_address")?,
        invoice_phone: optional_text(row, "invoice_phone")?,
        invoice_email: optional_text(row, "invoice_email")?,
        bank_name: optional_text(row, "bank_name")?,
        bank_account_name: optional_text(row, "bank_account_name")?,
        bank_account_no: optional_text(row, "bank_account_no")?,
        remark: optional_text(row, "remark")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_department(row: &sqlx::sqlite::SqliteRow) -> Result<Department, InfraError> {
    Ok(Department {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        parent_id: optional_uuid(row, "parent_id")?.map(Into::into),
        code: text(row, "code")?,
        name: text(row, "name")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_employee(row: &sqlx::sqlite::SqliteRow) -> Result<Employee, InfraError> {
    Ok(Employee {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        department_id: optional_uuid(row, "department_id")?.map(Into::into),
        code: text(row, "code")?,
        name: text(row, "name")?,
        roles: serde_json::from_value(json(row, "roles")?)
            .map_err(|error| InfraError::message(format!("人员角色无效: {error}")))?,
        phone: optional_text(row, "phone")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_unit_group(row: &sqlx::sqlite::SqliteRow) -> Result<UnitGroup, InfraError> {
    Ok(UnitGroup {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        code: text(row, "code")?,
        name: text(row, "name")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_unit_group_unit(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<UnitGroupUnit, InfraError> {
    Ok(UnitGroupUnit {
        id: uuid(row, "id")?,
        unit_group_id: uuid(row, "unit_group_id")?.into(),
        name: text(row, "name")?,
        factor_to_base: crate::sqlite::support::decimal(row, "factor_to_base")?,
        is_base: boolean(row, "is_base")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_dictionary_entry(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<DictionaryEntry, InfraError> {
    Ok(DictionaryEntry {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        dictionary_type: DictionaryType::parse(&text(row, "dictionary_type")?)
            .map_err(InfraError::from)?,
        code: text(row, "code")?,
        name: text(row, "name")?,
        sort_order: i32::try_from(integer(row, "sort_order")?)
            .map_err(|_| InfraError::message("字典排序超出整数范围"))?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_food_product_profile(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<FoodProductProfile, InfraError> {
    let shelf_life_days = row
        .try_get::<Option<i64>, _>("shelf_life_days")
        .map_err(InfraError::from)?
        .map(|days| i32::try_from(days).map_err(|_| InfraError::message("保质期超出整数范围")))
        .transpose()?;
    Ok(FoodProductProfile {
        id: uuid(row, "id")?,
        tenant_id: uuid(row, "tenant_id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        shelf_life_days,
        capabilities: FoodCapabilities {
            track_batch: boolean(row, "track_batch")?,
            track_expiry: boolean(row, "track_expiry")?,
            require_origin: boolean(row, "require_origin")?,
            require_quarantine: boolean(row, "require_quarantine")?,
        },
        storage_condition: optional_text(row, "storage_condition")?,
        origin: optional_text(row, "origin")?,
        allergens: optional_text(row, "allergens")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub(crate) fn map_setting(row: &sqlx::sqlite::SqliteRow) -> Result<SystemSetting, InfraError> {
    Ok(SystemSetting {
        id: uuid(row, "id")?,
        tenant_id: uuid(row, "tenant_id")?.into(),
        setting_key: text(row, "setting_key")?,
        value: json(row, "value_json")?,
        description: optional_text(row, "description")?,
        updated_by: optional_uuid(row, "updated_by")?.map(Into::into),
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub struct SqliteFoundationRepository {
    pool: SqlitePool,
}

impl SqliteFoundationRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl FoundationRepository for SqliteFoundationRepository {
    async fn company(&self, tenant_id: TenantId) -> Result<Option<CompanyProfile>, DomainError> {
        let row = sqlx::query("SELECT tenant_id, name, short_name, unified_social_credit_code, contact_name, phone, email, address, invoice_title, tax_number, invoice_address, invoice_phone, invoice_email, bank_name, bank_account_name, bank_account_no, remark, created_at, updated_at FROM company_profiles WHERE tenant_id=?1")
            .bind(tenant_id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(database_to_domain)?;
        row.as_ref()
            .map(map_company)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn departments(&self, tenant_id: TenantId) -> Result<Vec<Department>, DomainError> {
        let rows = sqlx::query("SELECT id, tenant_id, parent_id, code, name, active, created_at, updated_at FROM departments WHERE tenant_id=?1 ORDER BY code, id")
            .bind(tenant_id.to_string()).fetch_all(&self.pool).await.map_err(database_to_domain)?;
        rows.iter()
            .map(map_department)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)
    }

    async fn department(
        &self,
        tenant_id: TenantId,
        id: DepartmentId,
    ) -> Result<Option<Department>, DomainError> {
        let row = sqlx::query("SELECT id, tenant_id, parent_id, code, name, active, created_at, updated_at FROM departments WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string()).bind(id.to_string())
            .fetch_optional(&self.pool).await.map_err(database_to_domain)?;
        row.as_ref()
            .map(map_department)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn employees(&self, tenant_id: TenantId) -> Result<Vec<Employee>, DomainError> {
        let rows = sqlx::query("SELECT id, tenant_id, department_id, code, name, roles, phone, active, created_at, updated_at FROM employees WHERE tenant_id=?1 ORDER BY code, id")
            .bind(tenant_id.to_string()).fetch_all(&self.pool).await.map_err(database_to_domain)?;
        rows.iter()
            .map(map_employee)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)
    }

    async fn employee(
        &self,
        tenant_id: TenantId,
        id: EmployeeId,
    ) -> Result<Option<Employee>, DomainError> {
        let row = sqlx::query("SELECT id, tenant_id, department_id, code, name, roles, phone, active, created_at, updated_at FROM employees WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string()).bind(id.to_string())
            .fetch_optional(&self.pool).await.map_err(database_to_domain)?;
        row.as_ref()
            .map(map_employee)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn unit_groups(&self, tenant_id: TenantId) -> Result<Vec<UnitGroup>, DomainError> {
        let rows = sqlx::query("SELECT id, tenant_id, code, name, active, created_at, updated_at FROM unit_groups WHERE tenant_id=?1 ORDER BY code, id")
            .bind(tenant_id.to_string()).fetch_all(&self.pool).await.map_err(database_to_domain)?;
        rows.iter()
            .map(map_unit_group)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)
    }

    async fn unit_group(
        &self,
        tenant_id: TenantId,
        id: UnitGroupId,
    ) -> Result<Option<UnitGroup>, DomainError> {
        let row = sqlx::query("SELECT id, tenant_id, code, name, active, created_at, updated_at FROM unit_groups WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string()).bind(id.to_string())
            .fetch_optional(&self.pool).await.map_err(database_to_domain)?;
        row.as_ref()
            .map(map_unit_group)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn unit_group_units(
        &self,
        tenant_id: TenantId,
        unit_group_id: UnitGroupId,
    ) -> Result<Vec<UnitGroupUnit>, DomainError> {
        let rows = sqlx::query("SELECT id, unit_group_id, name, factor_to_base, is_base, active, created_at, updated_at FROM unit_group_units WHERE tenant_id=?1 AND unit_group_id=?2 ORDER BY is_base DESC, name, id")
            .bind(tenant_id.to_string()).bind(unit_group_id.to_string())
            .fetch_all(&self.pool).await.map_err(database_to_domain)?;
        rows.iter()
            .map(map_unit_group_unit)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)
    }

    async fn dictionary_entries(
        &self,
        tenant_id: TenantId,
        dictionary_type: Option<DictionaryType>,
    ) -> Result<Vec<DictionaryEntry>, DomainError> {
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT id, tenant_id, dictionary_type, code, name, sort_order, active, created_at, updated_at FROM dictionary_entries WHERE tenant_id=",
        );
        query.push_bind(tenant_id.to_string());
        if let Some(kind) = dictionary_type {
            query.push(" AND dictionary_type=").push_bind(kind.as_str());
        }
        query.push(" ORDER BY dictionary_type, sort_order, code, id");
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        rows.iter()
            .map(map_dictionary_entry)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)
    }

    async fn dictionary_entry(
        &self,
        tenant_id: TenantId,
        id: DictionaryEntryId,
    ) -> Result<Option<DictionaryEntry>, DomainError> {
        let row = sqlx::query("SELECT id, tenant_id, dictionary_type, code, name, sort_order, active, created_at, updated_at FROM dictionary_entries WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string()).bind(id.to_string())
            .fetch_optional(&self.pool).await.map_err(database_to_domain)?;
        row.as_ref()
            .map(map_dictionary_entry)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn settings(&self, tenant_id: TenantId) -> Result<Vec<SystemSetting>, DomainError> {
        let rows = sqlx::query("SELECT id, tenant_id, setting_key, value_json, description, updated_by, created_at, updated_at FROM system_settings WHERE tenant_id=?1 ORDER BY setting_key")
            .bind(tenant_id.to_string()).fetch_all(&self.pool).await.map_err(database_to_domain)?;
        rows.iter()
            .map(map_setting)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)
    }

    async fn food_product_profiles(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<FoodProductProfile>, DomainError> {
        let rows = sqlx::query("SELECT id, tenant_id, product_id, shelf_life_days, track_batch, track_expiry, require_origin, require_quarantine, storage_condition, origin, allergens, active, created_at, updated_at FROM food_product_profiles WHERE tenant_id=?1 ORDER BY product_id, id")
            .bind(tenant_id.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        rows.iter()
            .map(map_food_product_profile)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)
    }

    async fn food_product_profile(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Option<FoodProductProfile>, DomainError> {
        let row = sqlx::query("SELECT id, tenant_id, product_id, shelf_life_days, track_batch, track_expiry, require_origin, require_quarantine, storage_condition, origin, allergens, active, created_at, updated_at FROM food_product_profiles WHERE tenant_id=?1 AND product_id=?2")
            .bind(tenant_id.to_string())
            .bind(product_id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(database_to_domain)?;
        row.as_ref()
            .map(map_food_product_profile)
            .transpose()
            .map_err(DomainError::from)
    }
}
