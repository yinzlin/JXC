use async_trait::async_trait;
use serde_json::Value;

use jxc_application::{AppError, FoundationWritePort};
use jxc_domain::*;

use crate::{
    error::InfraError,
    repositories::foundation::{
        CompanyRow, DepartmentRow, DictionaryEntryRow, EmployeeRow, FoodProductProfileRow,
        SystemSettingRow, UnitGroupRow, UnitGroupUnitRow,
    },
    write::reserve_idempotency,
};

pub struct PgFoundationWriter {
    pool: sqlx::PgPool,
}

impl PgFoundationWriter {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl FoundationWritePort for PgFoundationWriter {
    async fn save_company(
        &self,
        company: &CompanyProfile,
        idempotency_key: &str,
    ) -> Result<CompanyProfile, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            let row = sqlx::query_as::<_, CompanyRow>(
                "SELECT tenant_id AS id, name, short_name, unified_social_credit_code, contact_name, phone, email, address, invoice_title, tax_number, invoice_address, invoice_phone, invoice_email, bank_name, bank_account_name, bank_account_no, remark, created_at, updated_at FROM company_profiles WHERE tenant_id=$1",
            )
            .bind(company.tenant_id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::conflict("幂等键对应的公司信息不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(row.into());
        }
        sqlx::query(
            r#"UPDATE company_profiles SET name=$2, short_name=$3, unified_social_credit_code=$4,
                   contact_name=$5, phone=$6, email=$7, address=$8, invoice_title=$9,
                   tax_number=$10, invoice_address=$11, invoice_phone=$12, invoice_email=$13,
                   bank_name=$14, bank_account_name=$15, bank_account_no=$16, remark=$17, updated_at=$18
               WHERE tenant_id=$1"#,
        )
        .bind(company.tenant_id.as_uuid())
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
        .bind(company.updated_at)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        sqlx::query("UPDATE tenants SET name=$2 WHERE id=$1")
            .bind(company.tenant_id.as_uuid())
            .bind(&company.name)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        let row = sqlx::query_as::<_, CompanyRow>(
            "SELECT tenant_id AS id, name, short_name, unified_social_credit_code, contact_name, phone, email, address, invoice_title, tax_number, invoice_address, invoice_phone, invoice_email, bank_name, bank_account_name, bank_account_no, remark, created_at, updated_at FROM company_profiles WHERE tenant_id=$1",
        )
        .bind(company.tenant_id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(row.into())
    }

    async fn save_department(
        &self,
        department: &Department,
        is_create: bool,
        idempotency_key: &str,
    ) -> Result<Department, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
                sqlx::query_as::<_, DepartmentRow>(
                    "SELECT id, tenant_id, parent_id, code, name, active, created_at, updated_at FROM departments WHERE tenant_id=$1 AND code=$2",
                )
                .bind(department.tenant_id.as_uuid())
                .bind(&department.code)
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
            } else {
                sqlx::query_as::<_, DepartmentRow>(
                    "SELECT id, tenant_id, parent_id, code, name, active, created_at, updated_at FROM departments WHERE tenant_id=$1 AND id=$2",
                )
                .bind(department.tenant_id.as_uuid())
                .bind(department.id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
            }
            .ok_or_else(|| AppError::conflict("幂等键对应的部门不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(row.into());
        }
        sqlx::query(
            r#"INSERT INTO departments (id, tenant_id, parent_id, code, name, active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
               ON CONFLICT (id) DO UPDATE SET parent_id=EXCLUDED.parent_id, code=EXCLUDED.code,
                   name=EXCLUDED.name, active=EXCLUDED.active, updated_at=EXCLUDED.updated_at"#,
        )
        .bind(department.id.as_uuid()).bind(department.tenant_id.as_uuid())
        .bind(department.parent_id.map(|id| id.as_uuid())).bind(&department.code)
        .bind(&department.name).bind(department.active)
        .bind(department.created_at).bind(department.updated_at)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
                sqlx::query_as::<_, EmployeeRow>(
                    "SELECT id, tenant_id, department_id, code, name, roles, phone, active, created_at, updated_at FROM employees WHERE tenant_id=$1 AND code=$2",
                )
                .bind(employee.tenant_id.as_uuid())
                .bind(&employee.code)
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
            } else {
                sqlx::query_as::<_, EmployeeRow>(
                    "SELECT id, tenant_id, department_id, code, name, roles, phone, active, created_at, updated_at FROM employees WHERE tenant_id=$1 AND id=$2",
                )
                .bind(employee.tenant_id.as_uuid())
                .bind(employee.id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
            }
            .ok_or_else(|| AppError::conflict("幂等键对应的人员不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(row.try_into()?);
        }
        sqlx::query(
            r#"INSERT INTO employees (id, tenant_id, department_id, code, name, roles, phone, active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
               ON CONFLICT (id) DO UPDATE SET department_id=EXCLUDED.department_id, code=EXCLUDED.code,
                   name=EXCLUDED.name, roles=EXCLUDED.roles, phone=EXCLUDED.phone,
                   active=EXCLUDED.active, updated_at=EXCLUDED.updated_at"#,
        )
        .bind(employee.id.as_uuid()).bind(employee.tenant_id.as_uuid())
        .bind(employee.department_id.map(|id| id.as_uuid())).bind(&employee.code)
        .bind(&employee.name)
        .bind(serde_json::to_value(&employee.roles).map_err(InfraError::message)?)
        .bind(&employee.phone)
        .bind(employee.active).bind(employee.created_at).bind(employee.updated_at)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            let saved_group = if is_create {
                sqlx::query_as::<_, UnitGroupRow>(
                    "SELECT id, tenant_id, code, name, active, created_at, updated_at FROM unit_groups WHERE tenant_id=$1 AND code=$2",
                )
                .bind(group.tenant_id.as_uuid())
                .bind(&group.code)
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
            } else {
                sqlx::query_as::<_, UnitGroupRow>(
                    "SELECT id, tenant_id, code, name, active, created_at, updated_at FROM unit_groups WHERE tenant_id=$1 AND id=$2",
                )
                .bind(group.tenant_id.as_uuid())
                .bind(group.id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
            }
            .ok_or_else(|| AppError::conflict("幂等键对应的单位组不存在"))?;
            let saved_units = sqlx::query_as::<_, UnitGroupUnitRow>(
                "SELECT id, unit_group_id, name, factor_to_base, is_base, active, created_at, updated_at FROM unit_group_units WHERE tenant_id=$1 AND unit_group_id=$2 ORDER BY is_base DESC, name, id",
            )
            .bind(group.tenant_id.as_uuid())
            .bind(saved_group.id)
            .fetch_all(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .into_iter()
            .map(Into::into)
            .collect();
            tx.commit().await.map_err(InfraError::from)?;
            return Ok((saved_group.into(), saved_units));
        }
        sqlx::query(
            r#"INSERT INTO unit_groups (id, tenant_id, code, name, active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7)
               ON CONFLICT (id) DO UPDATE SET code=EXCLUDED.code, name=EXCLUDED.name,
                   active=EXCLUDED.active, updated_at=EXCLUDED.updated_at"#,
        )
        .bind(group.id.as_uuid())
        .bind(group.tenant_id.as_uuid())
        .bind(&group.code)
        .bind(&group.name)
        .bind(group.active)
        .bind(group.created_at)
        .bind(group.updated_at)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        sqlx::query("DELETE FROM unit_group_units WHERE tenant_id=$1 AND unit_group_id=$2")
            .bind(group.tenant_id.as_uuid())
            .bind(group.id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        for unit in units {
            sqlx::query(
                r#"INSERT INTO unit_group_units
                   (id, tenant_id, unit_group_id, name, factor_to_base, is_base, active, created_at, updated_at)
                   VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)"#,
            )
            .bind(unit.id).bind(group.tenant_id.as_uuid()).bind(group.id.as_uuid())
            .bind(&unit.name).bind(unit.factor_to_base).bind(unit.is_base).bind(unit.active)
            .bind(unit.created_at).bind(unit.updated_at)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
                sqlx::query_as::<_, DictionaryEntryRow>(
                    "SELECT id, tenant_id, dictionary_type, code, name, sort_order, active, created_at, updated_at FROM dictionary_entries WHERE tenant_id=$1 AND dictionary_type=$2 AND code=$3",
                )
                .bind(entry.tenant_id.as_uuid())
                .bind(entry.dictionary_type.as_str())
                .bind(&entry.code)
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
            } else {
                sqlx::query_as::<_, DictionaryEntryRow>(
                    "SELECT id, tenant_id, dictionary_type, code, name, sort_order, active, created_at, updated_at FROM dictionary_entries WHERE tenant_id=$1 AND id=$2",
                )
                .bind(entry.tenant_id.as_uuid())
                .bind(entry.id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
            }
            .ok_or_else(|| AppError::conflict("幂等键对应的字典项不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(row.try_into()?);
        }
        sqlx::query(
            r#"INSERT INTO dictionary_entries
               (id, tenant_id, dictionary_type, code, name, sort_order, active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
               ON CONFLICT (id) DO UPDATE SET dictionary_type=EXCLUDED.dictionary_type, code=EXCLUDED.code,
                   name=EXCLUDED.name, sort_order=EXCLUDED.sort_order, active=EXCLUDED.active,
                   updated_at=EXCLUDED.updated_at"#,
        )
        .bind(entry.id.as_uuid()).bind(entry.tenant_id.as_uuid()).bind(entry.dictionary_type.as_str())
        .bind(&entry.code).bind(&entry.name).bind(entry.sort_order).bind(entry.active)
        .bind(entry.created_at).bind(entry.updated_at)
        .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(entry.clone())
    }

    async fn save_setting(
        &self,
        setting: &SystemSetting,
        idempotency_key: &str,
    ) -> Result<SystemSetting, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
               ON CONFLICT (tenant_id, setting_key) DO UPDATE SET value_json=EXCLUDED.value_json,
                   description=EXCLUDED.description, updated_by=EXCLUDED.updated_by,
                   updated_at=EXCLUDED.updated_at"#,
        )
        .bind(setting.id).bind(setting.tenant_id.as_uuid()).bind(&setting.setting_key)
        .bind(&setting.value).bind(&setting.description).bind(setting.updated_by.map(|id| id.as_uuid()))
        .bind(setting.created_at).bind(setting.updated_at)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("jxc-foundation:{}", profile.tenant_id))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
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

        let enabled = sqlx::query_scalar::<_, Value>(
            "SELECT value_json FROM system_settings WHERE tenant_id=$1 AND setting_key=$2",
        )
        .bind(profile.tenant_id.as_uuid())
        .bind(FOOD_EXTENSION_SETTING_KEY)
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .and_then(|value| value.as_bool());
        if enabled != Some(true) {
            return Err(AppError::conflict("食品行业扩展尚未启用"));
        }
        let product_active = sqlx::query_scalar::<_, bool>(
            "SELECT active FROM products WHERE tenant_id=$1 AND id=$2",
        )
        .bind(profile.tenant_id.as_uuid())
        .bind(profile.product_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if product_active != Some(true) {
            return Err(AppError::validation("商品不存在、不属于当前租户或已停用"));
        }

        sqlx::query(
            r#"INSERT INTO food_product_profiles
               (id, tenant_id, product_id, shelf_life_days, track_batch, track_expiry,
                require_origin, require_quarantine, storage_condition, origin, allergens,
                active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
               ON CONFLICT (tenant_id, product_id) DO UPDATE SET
                shelf_life_days=EXCLUDED.shelf_life_days, track_batch=EXCLUDED.track_batch,
                track_expiry=EXCLUDED.track_expiry, require_origin=EXCLUDED.require_origin,
                require_quarantine=EXCLUDED.require_quarantine,
                storage_condition=EXCLUDED.storage_condition, origin=EXCLUDED.origin,
                allergens=EXCLUDED.allergens, active=EXCLUDED.active, updated_at=EXCLUDED.updated_at"#,
        )
        .bind(profile.id)
        .bind(profile.tenant_id.as_uuid())
        .bind(profile.product_id.as_uuid())
        .bind(profile.shelf_life_days)
        .bind(profile.capabilities.track_batch)
        .bind(profile.capabilities.track_expiry)
        .bind(profile.capabilities.require_origin)
        .bind(profile.capabilities.require_quarantine)
        .bind(&profile.storage_condition)
        .bind(&profile.origin)
        .bind(&profile.allergens)
        .bind(profile.active)
        .bind(profile.created_at)
        .bind(profile.updated_at)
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
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    setting_key: &str,
) -> Result<Option<SystemSetting>, AppError> {
    Ok(sqlx::query_as::<_, SystemSettingRow>(
        "SELECT id, tenant_id, setting_key, value_json, description, updated_by, created_at, updated_at FROM system_settings WHERE tenant_id=$1 AND setting_key=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(setting_key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .map(Into::into))
}

async fn load_food_profile(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    product_id: ProductId,
) -> Result<Option<FoodProductProfile>, AppError> {
    Ok(sqlx::query_as::<_, FoodProductProfileRow>(
        "SELECT id, tenant_id, product_id, shelf_life_days, track_batch, track_expiry, require_origin, require_quarantine, storage_condition, origin, allergens, active, created_at, updated_at FROM food_product_profiles WHERE tenant_id=$1 AND product_id=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(product_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .map(Into::into))
}
