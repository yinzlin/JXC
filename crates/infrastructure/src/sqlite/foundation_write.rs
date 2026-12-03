use async_trait::async_trait;
use serde_json::Value;

use jxc_application::{AppError, FoundationWritePort};
use jxc_domain::*;

use crate::{
    error::InfraError,
    sqlite::{
        foundation::{
            map_company, map_department, map_dictionary_entry, map_employee,
            map_food_product_profile, map_setting, map_unit_group, map_unit_group_unit,
        },
        support::timestamp,
        write::{begin_immediate, reserve_idempotency},
    },
};

pub struct SqliteFoundationWriter {
    pool: sqlx::SqlitePool,
}

impl SqliteFoundationWriter {
    pub fn new(pool: sqlx::SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl FoundationWritePort for SqliteFoundationWriter {
    async fn save_company(
        &self,
        company: &CompanyProfile,
        idempotency_key: &str,
    ) -> Result<CompanyProfile, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            company.tenant_id,
            idempotency_key,
            "company.update",
            "company",
            &company.tenant_id.to_string(),
        )
        .await?;
        if !inserted {
            let row = sqlx::query("SELECT tenant_id, name, short_name, unified_social_credit_code, contact_name, phone, email, address, invoice_title, tax_number, invoice_address, invoice_phone, invoice_email, bank_name, bank_account_name, bank_account_no, remark, created_at, updated_at FROM company_profiles WHERE tenant_id=?1")
                .bind(company.tenant_id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
                .ok_or_else(|| AppError::conflict("幂等键对应的公司信息不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_company(&row).map_err(Into::into);
        }
        sqlx::query(
            r#"UPDATE company_profiles SET name=?2, short_name=?3, unified_social_credit_code=?4,
                   contact_name=?5, phone=?6, email=?7, address=?8, invoice_title=?9,
                   tax_number=?10, invoice_address=?11, invoice_phone=?12, invoice_email=?13,
                   bank_name=?14, bank_account_name=?15, bank_account_no=?16, remark=?17, updated_at=?18
               WHERE tenant_id=?1"#,
        )
        .bind(company.tenant_id.to_string())
        .bind(&company.name)
        .bind(&company.short_name)
        .bind(&company.unified_social_credit_code)
        .bind(&company.contact_name)
        .bind(&company.phone)
        .bind(&company.email)
        .bind(&company.address)
        .bind(&company.invoice_title)
        .bind(&company.tax_number)
        .bind(&company.invoice_address)
        .bind(&company.invoice_phone)
        .bind(&company.invoice_email)
        .bind(&company.bank_name)
        .bind(&company.bank_account_name)
        .bind(&company.bank_account_no)
        .bind(&company.remark)
        .bind(timestamp(company.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        sqlx::query("UPDATE tenants SET name=?2 WHERE id=?1")
            .bind(company.tenant_id.to_string())
            .bind(&company.name)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        let row = sqlx::query("SELECT tenant_id, name, short_name, unified_social_credit_code, contact_name, phone, email, address, invoice_title, tax_number, invoice_address, invoice_phone, invoice_email, bank_name, bank_account_name, bank_account_no, remark, created_at, updated_at FROM company_profiles WHERE tenant_id=?1")
            .bind(company.tenant_id.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        map_company(&row).map_err(Into::into)
    }

    async fn save_department(
        &self,
        department: &Department,
        is_create: bool,
        idempotency_key: &str,
    ) -> Result<Department, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let operation = if is_create {
            "department.create"
        } else {
            "department.update"
        };
        let reference = if is_create {
            department.code.clone()
        } else {
            department.id.to_string()
        };
        let inserted = reserve_idempotency(
            &mut tx,
            department.tenant_id,
            idempotency_key,
            operation,
            "department",
            &reference,
        )
        .await?;
        if !inserted {
            let row = if is_create {
                sqlx::query("SELECT id, tenant_id, parent_id, code, name, active, created_at, updated_at FROM departments WHERE tenant_id=?1 AND code=?2")
                    .bind(department.tenant_id.to_string())
                    .bind(&department.code)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(InfraError::from)?
            } else {
                sqlx::query("SELECT id, tenant_id, parent_id, code, name, active, created_at, updated_at FROM departments WHERE tenant_id=?1 AND id=?2")
                    .bind(department.tenant_id.to_string())
                    .bind(department.id.to_string())
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(InfraError::from)?
            }
            .ok_or_else(|| AppError::conflict("幂等键对应的部门不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_department(&row).map_err(Into::into);
        }
        sqlx::query(
            r#"INSERT INTO departments (id, tenant_id, parent_id, code, name, active, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
               ON CONFLICT (id) DO UPDATE SET parent_id=excluded.parent_id, code=excluded.code,
                   name=excluded.name, active=excluded.active, updated_at=excluded.updated_at"#,
        )
        .bind(department.id.to_string()).bind(department.tenant_id.to_string())
        .bind(department.parent_id.map(|id| id.to_string())).bind(&department.code)
        .bind(&department.name).bind(i64::from(department.active))
        .bind(timestamp(department.created_at)).bind(timestamp(department.updated_at))
        .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(department.clone())
    }

    async fn save_employee(
        &self,
        employee: &Employee,
        is_create: bool,
        idempotency_key: &str,
    ) -> Result<Employee, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let operation = if is_create {
            "employee.create"
        } else {
            "employee.update"
        };
        let reference = if is_create {
            employee.code.clone()
        } else {
            employee.id.to_string()
        };
        let inserted = reserve_idempotency(
            &mut tx,
            employee.tenant_id,
            idempotency_key,
            operation,
            "employee",
            &reference,
        )
        .await?;
        if !inserted {
            let row = if is_create {
                sqlx::query("SELECT id, tenant_id, department_id, code, name, roles, phone, active, created_at, updated_at FROM employees WHERE tenant_id=?1 AND code=?2")
                    .bind(employee.tenant_id.to_string())
                    .bind(&employee.code)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(InfraError::from)?
            } else {
                sqlx::query("SELECT id, tenant_id, department_id, code, name, roles, phone, active, created_at, updated_at FROM employees WHERE tenant_id=?1 AND id=?2")
                    .bind(employee.tenant_id.to_string())
                    .bind(employee.id.to_string())
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(InfraError::from)?
            }
            .ok_or_else(|| AppError::conflict("幂等键对应的人员不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_employee(&row).map_err(Into::into);
        }
        sqlx::query(
            r#"INSERT INTO employees (id, tenant_id, department_id, code, name, roles, phone, active, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
               ON CONFLICT (id) DO UPDATE SET department_id=excluded.department_id, code=excluded.code,
                   name=excluded.name, roles=excluded.roles, phone=excluded.phone,
                   active=excluded.active, updated_at=excluded.updated_at"#,
        )
        .bind(employee.id.to_string()).bind(employee.tenant_id.to_string())
        .bind(employee.department_id.map(|id| id.to_string())).bind(&employee.code)
        .bind(&employee.name)
        .bind(serde_json::to_string(&employee.roles).map_err(InfraError::message)?)
        .bind(&employee.phone).bind(i64::from(employee.active))
        .bind(timestamp(employee.created_at)).bind(timestamp(employee.updated_at))
        .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(employee.clone())
    }

    async fn save_unit_group(
        &self,
        group: &UnitGroup,
        units: &[UnitGroupUnit],
        is_create: bool,
        idempotency_key: &str,
    ) -> Result<(UnitGroup, Vec<UnitGroupUnit>), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let operation = if is_create {
            "unit_group.create"
        } else {
            "unit_group.update"
        };
        let reference = if is_create {
            group.code.clone()
        } else {
            group.id.to_string()
        };
        let inserted = reserve_idempotency(
            &mut tx,
            group.tenant_id,
            idempotency_key,
            operation,
            "unit_group",
            &reference,
        )
        .await?;
        if !inserted {
            let row = if is_create {
                sqlx::query("SELECT id, tenant_id, code, name, active, created_at, updated_at FROM unit_groups WHERE tenant_id=?1 AND code=?2")
                    .bind(group.tenant_id.to_string())
                    .bind(&group.code)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(InfraError::from)?
            } else {
                sqlx::query("SELECT id, tenant_id, code, name, active, created_at, updated_at FROM unit_groups WHERE tenant_id=?1 AND id=?2")
                    .bind(group.tenant_id.to_string())
                    .bind(group.id.to_string())
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(InfraError::from)?
            }
            .ok_or_else(|| AppError::conflict("幂等键对应的单位组不存在"))?;
            let saved_group = map_unit_group(&row)?;
            let unit_rows = sqlx::query("SELECT id, unit_group_id, name, factor_to_base, is_base, active, created_at, updated_at FROM unit_group_units WHERE tenant_id=?1 AND unit_group_id=?2 ORDER BY is_base DESC, name, id")
                .bind(group.tenant_id.to_string())
                .bind(saved_group.id.to_string())
                .fetch_all(&mut *tx)
                .await
                .map_err(InfraError::from)?;
            let saved_units = unit_rows
                .iter()
                .map(map_unit_group_unit)
                .collect::<Result<Vec<_>, _>>()?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok((saved_group, saved_units));
        }
        sqlx::query(
            r#"INSERT INTO unit_groups (id, tenant_id, code, name, active, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7)
               ON CONFLICT (id) DO UPDATE SET code=excluded.code, name=excluded.name,
                   active=excluded.active, updated_at=excluded.updated_at"#,
        )
        .bind(group.id.to_string())
        .bind(group.tenant_id.to_string())
        .bind(&group.code)
        .bind(&group.name)
        .bind(i64::from(group.active))
        .bind(timestamp(group.created_at))
        .bind(timestamp(group.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        sqlx::query("DELETE FROM unit_group_units WHERE tenant_id=?1 AND unit_group_id=?2")
            .bind(group.tenant_id.to_string())
            .bind(group.id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        for unit in units {
            sqlx::query(
                r#"INSERT INTO unit_group_units
                   (id, tenant_id, unit_group_id, name, factor_to_base, is_base, active, created_at, updated_at)
                   VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)"#,
            )
            .bind(unit.id.to_string()).bind(group.tenant_id.to_string()).bind(group.id.to_string())
            .bind(&unit.name).bind(unit.factor_to_base.to_string()).bind(i64::from(unit.is_base))
            .bind(i64::from(unit.active)).bind(timestamp(unit.created_at)).bind(timestamp(unit.updated_at))
            .execute(&mut *tx).await.map_err(InfraError::from)?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok((group.clone(), units.to_vec()))
    }

    async fn save_dictionary_entry(
        &self,
        entry: &DictionaryEntry,
        is_create: bool,
        idempotency_key: &str,
    ) -> Result<DictionaryEntry, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let operation = if is_create {
            "dictionary_entry.create"
        } else {
            "dictionary_entry.update"
        };
        let reference = if is_create {
            format!("{}:{}", entry.dictionary_type.as_str(), entry.code)
        } else {
            entry.id.to_string()
        };
        let inserted = reserve_idempotency(
            &mut tx,
            entry.tenant_id,
            idempotency_key,
            operation,
            "dictionary_entry",
            &reference,
        )
        .await?;
        if !inserted {
            let row = if is_create {
                sqlx::query("SELECT id, tenant_id, dictionary_type, code, name, sort_order, active, created_at, updated_at FROM dictionary_entries WHERE tenant_id=?1 AND dictionary_type=?2 AND code=?3")
                    .bind(entry.tenant_id.to_string())
                    .bind(entry.dictionary_type.as_str())
                    .bind(&entry.code)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(InfraError::from)?
            } else {
                sqlx::query("SELECT id, tenant_id, dictionary_type, code, name, sort_order, active, created_at, updated_at FROM dictionary_entries WHERE tenant_id=?1 AND id=?2")
                    .bind(entry.tenant_id.to_string())
                    .bind(entry.id.to_string())
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(InfraError::from)?
            }
            .ok_or_else(|| AppError::conflict("幂等键对应的字典项不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_dictionary_entry(&row).map_err(Into::into);
        }
        sqlx::query(
            r#"INSERT INTO dictionary_entries
               (id, tenant_id, dictionary_type, code, name, sort_order, active, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
               ON CONFLICT (id) DO UPDATE SET dictionary_type=excluded.dictionary_type, code=excluded.code,
                   name=excluded.name, sort_order=excluded.sort_order, active=excluded.active,
                   updated_at=excluded.updated_at"#,
        )
        .bind(entry.id.to_string()).bind(entry.tenant_id.to_string()).bind(entry.dictionary_type.as_str())
        .bind(&entry.code).bind(&entry.name).bind(i64::from(entry.sort_order)).bind(i64::from(entry.active))
        .bind(timestamp(entry.created_at)).bind(timestamp(entry.updated_at))
        .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(entry.clone())
    }

    async fn save_setting(
        &self,
        setting: &SystemSetting,
        idempotency_key: &str,
    ) -> Result<SystemSetting, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            setting.tenant_id,
            idempotency_key,
            "system_setting.save",
            "system_setting",
            &setting.setting_key,
        )
        .await?;
        if !inserted {
            let saved = load_setting(&mut tx, setting.tenant_id, &setting.setting_key)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键对应的系统参数不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(saved);
        }
        sqlx::query(
            r#"INSERT INTO system_settings
               (id, tenant_id, setting_key, value_json, description, updated_by, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
               ON CONFLICT (tenant_id, setting_key) DO UPDATE SET value_json=excluded.value_json,
                   description=excluded.description, updated_by=excluded.updated_by,
                   updated_at=excluded.updated_at"#,
        )
        .bind(setting.id.to_string()).bind(setting.tenant_id.to_string()).bind(&setting.setting_key)
        .bind(serde_json::to_string(&setting.value).map_err(InfraError::message)?)
        .bind(&setting.description).bind(setting.updated_by.map(|id| id.to_string()))
        .bind(timestamp(setting.created_at)).bind(timestamp(setting.updated_at))
        .execute(&mut *tx).await.map_err(InfraError::from)?;
        let saved = load_setting(&mut tx, setting.tenant_id, &setting.setting_key)
            .await?
            .ok_or_else(|| AppError::conflict("系统参数保存失败"))?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn save_food_product_profile(
        &self,
        profile: &FoodProductProfile,
        idempotency_key: &str,
    ) -> Result<FoodProductProfile, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            profile.tenant_id,
            idempotency_key,
            "food_product_profile.save",
            "food_product_profile",
            &profile.product_id.to_string(),
        )
        .await?;
        if !inserted {
            let saved = load_food_profile(&mut tx, profile.tenant_id, profile.product_id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键对应的食品档案不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(saved);
        }

        let enabled = sqlx::query_scalar::<_, String>(
            "SELECT value_json FROM system_settings WHERE tenant_id=?1 AND setting_key=?2",
        )
        .bind(profile.tenant_id.to_string())
        .bind(FOOD_EXTENSION_SETTING_KEY)
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .and_then(|value| serde_json::from_str::<Value>(&value).ok())
        .and_then(|value| value.as_bool());
        if enabled != Some(true) {
            return Err(AppError::conflict("食品行业扩展尚未启用"));
        }
        let product_active = sqlx::query_scalar::<_, i64>(
            "SELECT active FROM products WHERE tenant_id=?1 AND id=?2",
        )
        .bind(profile.tenant_id.to_string())
        .bind(profile.product_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if product_active != Some(1) {
            return Err(AppError::validation("商品不存在、不属于当前租户或已停用"));
        }

        sqlx::query(
            r#"INSERT INTO food_product_profiles
               (id, tenant_id, product_id, shelf_life_days, track_batch, track_expiry,
                require_origin, require_quarantine, storage_condition, origin, allergens,
                active, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
               ON CONFLICT (tenant_id, product_id) DO UPDATE SET
                shelf_life_days=excluded.shelf_life_days, track_batch=excluded.track_batch,
                track_expiry=excluded.track_expiry, require_origin=excluded.require_origin,
                require_quarantine=excluded.require_quarantine,
                storage_condition=excluded.storage_condition, origin=excluded.origin,
                allergens=excluded.allergens, active=excluded.active, updated_at=excluded.updated_at"#,
        )
        .bind(profile.id.to_string())
        .bind(profile.tenant_id.to_string())
        .bind(profile.product_id.to_string())
        .bind(profile.shelf_life_days)
        .bind(i64::from(profile.capabilities.track_batch))
        .bind(i64::from(profile.capabilities.track_expiry))
        .bind(i64::from(profile.capabilities.require_origin))
        .bind(i64::from(profile.capabilities.require_quarantine))
        .bind(&profile.storage_condition)
        .bind(&profile.origin)
        .bind(&profile.allergens)
        .bind(i64::from(profile.active))
        .bind(timestamp(profile.created_at))
        .bind(timestamp(profile.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let saved = load_food_profile(&mut tx, profile.tenant_id, profile.product_id)
            .await?
            .ok_or_else(|| AppError::conflict("食品档案保存失败"))?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }
}

async fn load_setting(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    setting_key: &str,
) -> Result<Option<SystemSetting>, AppError> {
    let row = sqlx::query(
        "SELECT id, tenant_id, setting_key, value_json, description, updated_by, created_at, updated_at FROM system_settings WHERE tenant_id=?1 AND setting_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(setting_key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    row.as_ref()
        .map(map_setting)
        .transpose()
        .map_err(Into::into)
}

async fn load_food_profile(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    product_id: ProductId,
) -> Result<Option<FoodProductProfile>, AppError> {
    let row = sqlx::query(
        "SELECT id, tenant_id, product_id, shelf_life_days, track_batch, track_expiry, require_origin, require_quarantine, storage_condition, origin, allergens, active, created_at, updated_at FROM food_product_profiles WHERE tenant_id=?1 AND product_id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(product_id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    row.as_ref()
        .map(map_food_product_profile)
        .transpose()
        .map_err(Into::into)
}
