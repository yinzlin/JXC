use std::sync::Arc;

use chrono::Utc;
use jxc_contracts::*;
use jxc_domain::{
    CompanyProfile, CompanyProfileChanges, Department, DepartmentId, DictionaryEntry,
    DictionaryEntryId, DictionaryType, Employee, EmployeeId, EmployeeRole,
    FOOD_EXTENSION_SETTING_KEY, FoodProductProfile, FoundationRepository, ProductId, SystemSetting,
    TenantId, UnitGroup, UnitGroupId, UnitGroupUnit,
};
use uuid::Uuid;

use crate::{ActorContext, AppError, FoundationWritePort, require_admin};

pub struct FoundationService {
    repository: Arc<dyn FoundationRepository>,
    writer: Arc<dyn FoundationWritePort>,
}

impl FoundationService {
    pub fn new(
        repository: Arc<dyn FoundationRepository>,
        writer: Arc<dyn FoundationWritePort>,
    ) -> Self {
        Self { repository, writer }
    }

    pub async fn company(&self, actor: ActorContext) -> Result<CompanyDto, AppError> {
        let company = self
            .repository
            .company(actor.tenant_id)
            .await?
            .ok_or_else(|| AppError::not_found("公司信息不存在"))?;
        Ok(company_dto(company))
    }

    pub async fn save_company(
        &self,
        actor: ActorContext,
        request: SaveCompanyRequest,
        idempotency_key: &str,
    ) -> Result<CompanyDto, AppError> {
        require_admin(actor.role)?;
        let mut company = self
            .repository
            .company(actor.tenant_id)
            .await?
            .ok_or_else(|| AppError::not_found("公司信息不存在"))?;
        company.update(CompanyProfileChanges {
            name: request.name,
            short_name: request.short_name,
            unified_social_credit_code: request.unified_social_credit_code,
            contact_name: request.contact_name,
            phone: request.phone,
            email: request.email,
            address: request.address,
            invoice_title: request.invoice_title,
            tax_number: request.tax_number,
            invoice_address: request.invoice_address,
            invoice_phone: request.invoice_phone,
            invoice_email: request.invoice_email,
            bank_name: request.bank_name,
            bank_account_name: request.bank_account_name,
            bank_account_no: request.bank_account_no,
            remark: request.remark,
        })?;
        let saved = self.writer.save_company(&company, idempotency_key).await?;
        Ok(company_dto(saved))
    }

    pub async fn list_departments(
        &self,
        actor: ActorContext,
    ) -> Result<Vec<DepartmentDto>, AppError> {
        Ok(self
            .repository
            .departments(actor.tenant_id)
            .await?
            .into_iter()
            .map(|item| DepartmentDto {
                id: item.id.as_uuid(),
                parent_id: item.parent_id.map(|id| id.as_uuid()),
                code: item.code,
                name: item.name,
                active: item.active,
            })
            .collect())
    }

    pub async fn save_department(
        &self,
        actor: ActorContext,
        id: Option<DepartmentId>,
        request: SaveDepartmentRequest,
        idempotency_key: &str,
    ) -> Result<DepartmentDto, AppError> {
        require_admin(actor.role)?;
        let active = request.active;
        let department = match id {
            None => {
                let mut department = Department::new(
                    actor.tenant_id,
                    request.parent_id.map(Into::into),
                    request.code,
                    request.name,
                )?;
                department.active = active;
                department
            }
            Some(id) => {
                let mut department = self
                    .repository
                    .department(actor.tenant_id, id)
                    .await?
                    .ok_or_else(|| AppError::not_found("部门不存在"))?;
                department.update(
                    request.parent_id.map(Into::into),
                    request.name,
                    request.active,
                )?;
                department
            }
        };
        self.validate_department(&department).await?;
        ensure_unique_code(
            &self.repository.departments(actor.tenant_id).await?,
            department.id.as_uuid(),
            &department.code,
            "部门编码",
            id.is_none(),
        )?;
        let saved = self
            .writer
            .save_department(&department, id.is_none(), idempotency_key)
            .await?;
        Ok(DepartmentDto {
            id: saved.id.as_uuid(),
            parent_id: saved.parent_id.map(|id| id.as_uuid()),
            code: saved.code,
            name: saved.name,
            active: saved.active,
        })
    }

    async fn validate_department(&self, department: &Department) -> Result<(), AppError> {
        let Some(parent_id) = department.parent_id else {
            return Ok(());
        };
        let mut current = Some(parent_id);
        let mut visited = 0;
        while let Some(id) = current {
            if id == department.id {
                return Err(AppError::validation("部门层级不能形成循环"));
            }
            visited += 1;
            if visited > 100 {
                return Err(AppError::validation("部门层级不能超过 100 层"));
            }
            let parent = self
                .repository
                .department(department.tenant_id, id)
                .await?
                .ok_or_else(|| AppError::validation("上级部门不存在或不属于当前租户"))?;
            if !parent.active {
                return Err(AppError::validation("上级部门已停用"));
            }
            current = parent.parent_id;
        }
        Ok(())
    }

    pub async fn list_employees(&self, actor: ActorContext) -> Result<Vec<EmployeeDto>, AppError> {
        Ok(self
            .repository
            .employees(actor.tenant_id)
            .await?
            .into_iter()
            .map(employee_dto)
            .collect())
    }

    pub async fn save_employee(
        &self,
        actor: ActorContext,
        id: Option<EmployeeId>,
        request: SaveEmployeeRequest,
        idempotency_key: &str,
    ) -> Result<EmployeeDto, AppError> {
        require_admin(actor.role)?;
        let active = request.active;
        let employee = match id {
            None => {
                let mut employee = Employee::new(
                    actor.tenant_id,
                    request.department_id.map(Into::into),
                    request.code,
                    request.name,
                    request.roles,
                    request.phone,
                )?;
                employee.active = active;
                employee
            }
            Some(id) => {
                let mut employee = self
                    .repository
                    .employee(actor.tenant_id, id)
                    .await?
                    .ok_or_else(|| AppError::not_found("人员不存在"))?;
                employee.update(
                    request.department_id.map(Into::into),
                    request.name,
                    request.roles,
                    request.phone,
                    request.active,
                )?;
                employee
            }
        };
        self.validate_department_reference(actor.tenant_id, employee.department_id)
            .await?;
        ensure_unique_code(
            &self.repository.employees(actor.tenant_id).await?,
            employee.id.as_uuid(),
            &employee.code,
            "人员编码",
            id.is_none(),
        )?;
        let saved = self
            .writer
            .save_employee(&employee, id.is_none(), idempotency_key)
            .await?;
        Ok(employee_dto(saved))
    }

    pub async fn validate_employee(
        &self,
        tenant_id: TenantId,
        id: Option<EmployeeId>,
    ) -> Result<(), AppError> {
        if let Some(id) = id {
            let employee = self
                .repository
                .employee(tenant_id, id)
                .await?
                .ok_or_else(|| AppError::validation("仓库负责人不存在或不属于当前租户"))?;
            if !employee.active {
                return Err(AppError::validation("仓库负责人已停用"));
            }
        }
        Ok(())
    }

    async fn validate_department_reference(
        &self,
        tenant_id: TenantId,
        id: Option<DepartmentId>,
    ) -> Result<(), AppError> {
        if let Some(id) = id {
            let department = self
                .repository
                .department(tenant_id, id)
                .await?
                .ok_or_else(|| AppError::validation("所属部门不存在或不属于当前租户"))?;
            if !department.active {
                return Err(AppError::validation("所属部门已停用"));
            }
        }
        Ok(())
    }

    pub async fn list_unit_groups(
        &self,
        actor: ActorContext,
    ) -> Result<Vec<UnitGroupDto>, AppError> {
        let mut result = Vec::new();
        for group in self.repository.unit_groups(actor.tenant_id).await? {
            let units = self
                .repository
                .unit_group_units(actor.tenant_id, group.id)
                .await?;
            result.push(unit_group_dto(group, units));
        }
        Ok(result)
    }

    pub async fn save_unit_group(
        &self,
        actor: ActorContext,
        id: Option<UnitGroupId>,
        request: SaveUnitGroupRequest,
        idempotency_key: &str,
    ) -> Result<UnitGroupDto, AppError> {
        require_admin(actor.role)?;
        let active = request.active;
        let group = match id {
            None => {
                let mut group = UnitGroup::new(actor.tenant_id, request.code, request.name)?;
                group.active = active;
                group
            }
            Some(id) => {
                let mut group = self
                    .repository
                    .unit_group(actor.tenant_id, id)
                    .await?
                    .ok_or_else(|| AppError::not_found("单位组不存在"))?;
                group.update(request.name, request.active)?;
                group
            }
        };
        ensure_unique_code(
            &self.repository.unit_groups(actor.tenant_id).await?,
            group.id.as_uuid(),
            &group.code,
            "单位组编码",
            id.is_none(),
        )?;
        let existing = self
            .repository
            .unit_group_units(actor.tenant_id, group.id)
            .await?;
        let mut units = Vec::with_capacity(request.units.len());
        let now = Utc::now();
        for input in request.units {
            let previous = input
                .id
                .and_then(|id| existing.iter().find(|unit| unit.id == id));
            if input.id.is_some() && previous.is_none() {
                return Err(AppError::validation("单位不属于当前单位组"));
            }
            let unit = UnitGroupUnit {
                id: input.id.unwrap_or_else(Uuid::now_v7),
                unit_group_id: group.id,
                name: input.name.trim().to_string(),
                factor_to_base: input.factor_to_base,
                is_base: input.is_base,
                active: input.active,
                created_at: previous.map_or(now, |unit| unit.created_at),
                updated_at: now,
            };
            unit.validate()?;
            units.push(unit);
        }
        if units
            .iter()
            .filter(|unit| unit.is_base && unit.active)
            .count()
            != 1
        {
            return Err(AppError::validation(
                "每个单位组必须且只能有一个启用的基准单位",
            ));
        }
        let mut names = std::collections::BTreeSet::new();
        for unit in &units {
            if !names.insert(unit.name.clone()) {
                return Err(AppError::validation("单位组内单位名称不能重复"));
            }
        }
        let (saved_group, saved_units) = self
            .writer
            .save_unit_group(&group, &units, id.is_none(), idempotency_key)
            .await?;
        Ok(unit_group_dto(saved_group, saved_units))
    }

    pub async fn validate_unit_group(
        &self,
        tenant_id: jxc_domain::TenantId,
        id: Option<UnitGroupId>,
    ) -> Result<(), AppError> {
        if let Some(id) = id {
            let group = self
                .repository
                .unit_group(tenant_id, id)
                .await?
                .ok_or_else(|| AppError::validation("单位组不存在或不属于当前租户"))?;
            if !group.active {
                return Err(AppError::validation("单位组已停用"));
            }
        }
        Ok(())
    }

    pub async fn list_dictionary_entries(
        &self,
        actor: ActorContext,
        dictionary_type: Option<DictionaryType>,
    ) -> Result<Vec<DictionaryEntryDto>, AppError> {
        Ok(self
            .repository
            .dictionary_entries(actor.tenant_id, dictionary_type)
            .await?
            .into_iter()
            .map(|entry| DictionaryEntryDto {
                id: entry.id.as_uuid(),
                dictionary_type: entry.dictionary_type,
                code: entry.code,
                name: entry.name,
                sort_order: entry.sort_order,
                active: entry.active,
            })
            .collect())
    }

    pub async fn save_dictionary_entry(
        &self,
        actor: ActorContext,
        id: Option<DictionaryEntryId>,
        request: SaveDictionaryEntryRequest,
        idempotency_key: &str,
    ) -> Result<DictionaryEntryDto, AppError> {
        require_admin(actor.role)?;
        let active = request.active;
        let entry = match id {
            None => {
                let mut entry = DictionaryEntry::new(
                    actor.tenant_id,
                    request.dictionary_type,
                    request.code,
                    request.name,
                    request.sort_order,
                )?;
                entry.active = active;
                entry
            }
            Some(id) => {
                let mut entry = self
                    .repository
                    .dictionary_entry(actor.tenant_id, id)
                    .await?
                    .ok_or_else(|| AppError::not_found("字典项不存在"))?;
                if entry.dictionary_type != request.dictionary_type {
                    return Err(AppError::validation("字典项类型不能修改"));
                }
                entry.update(request.name, request.sort_order, request.active)?;
                entry
            }
        };
        ensure_unique_code(
            &self
                .repository
                .dictionary_entries(actor.tenant_id, Some(entry.dictionary_type))
                .await?,
            entry.id.as_uuid(),
            &entry.code,
            "字典编码",
            id.is_none(),
        )?;
        let saved = self
            .writer
            .save_dictionary_entry(&entry, id.is_none(), idempotency_key)
            .await?;
        Ok(DictionaryEntryDto {
            id: saved.id.as_uuid(),
            dictionary_type: saved.dictionary_type,
            code: saved.code,
            name: saved.name,
            sort_order: saved.sort_order,
            active: saved.active,
        })
    }

    pub async fn validate_region(
        &self,
        tenant_id: jxc_domain::TenantId,
        id: Option<DictionaryEntryId>,
    ) -> Result<(), AppError> {
        if let Some(id) = id {
            let entry = self
                .repository
                .dictionary_entry(tenant_id, id)
                .await?
                .ok_or_else(|| AppError::validation("地区不存在或不属于当前租户"))?;
            if entry.dictionary_type != DictionaryType::Region || !entry.active {
                return Err(AppError::validation("地区字典无效或已停用"));
            }
        }
        Ok(())
    }

    pub async fn list_settings(
        &self,
        actor: ActorContext,
    ) -> Result<Vec<SystemSettingDto>, AppError> {
        Ok(self
            .repository
            .settings(actor.tenant_id)
            .await?
            .into_iter()
            .map(|setting| SystemSettingDto {
                setting_key: setting.setting_key,
                value: setting.value,
                description: setting.description,
                updated_at: setting.updated_at,
            })
            .collect())
    }

    pub async fn save_setting(
        &self,
        actor: ActorContext,
        request: SaveSystemSettingRequest,
        idempotency_key: &str,
    ) -> Result<SystemSettingDto, AppError> {
        require_admin(actor.role)?;
        let now = Utc::now();
        let existing = self
            .repository
            .settings(actor.tenant_id)
            .await?
            .into_iter()
            .find(|setting| setting.setting_key == request.setting_key);
        let setting = SystemSetting {
            id: existing.as_ref().map_or_else(Uuid::now_v7, |item| item.id),
            tenant_id: actor.tenant_id,
            setting_key: request.setting_key.trim().to_string(),
            value: request.value,
            description: request
                .description
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            updated_by: Some(actor.user_id),
            created_at: existing.as_ref().map_or(now, |item| item.created_at),
            updated_at: now,
        };
        setting.validate()?;
        let saved = self.writer.save_setting(&setting, idempotency_key).await?;
        Ok(SystemSettingDto {
            setting_key: saved.setting_key,
            value: saved.value,
            description: saved.description,
            updated_at: saved.updated_at,
        })
    }

    pub async fn food_extension_state(
        &self,
        actor: ActorContext,
    ) -> Result<FoodExtensionStateDto, AppError> {
        let enabled = self.food_extension_enabled(actor.tenant_id).await?;
        let profiles = if enabled {
            self.repository
                .food_product_profiles(actor.tenant_id)
                .await?
                .into_iter()
                .map(food_product_profile_dto)
                .collect()
        } else {
            Vec::new()
        };
        Ok(FoodExtensionStateDto {
            code: "food".into(),
            enabled,
            profiles,
            capability_catalog: food_capability_catalog(),
        })
    }

    pub async fn save_food_product_profile(
        &self,
        actor: ActorContext,
        product_id: ProductId,
        request: SaveFoodProductProfileRequest,
        idempotency_key: &str,
    ) -> Result<FoodProductProfileDto, AppError> {
        require_admin(actor.role)?;
        if !self.food_extension_enabled(actor.tenant_id).await? {
            return Err(AppError::conflict("食品行业扩展尚未启用"));
        }
        let profile = match self
            .repository
            .food_product_profile(actor.tenant_id, product_id)
            .await?
        {
            Some(mut profile) => {
                profile.update(
                    request.shelf_life_days,
                    request.capabilities,
                    request.storage_condition,
                    request.origin,
                    request.allergens,
                    request.active,
                )?;
                profile
            }
            None => {
                let mut profile = FoodProductProfile::new(
                    actor.tenant_id,
                    product_id,
                    request.shelf_life_days,
                    request.capabilities,
                    request.storage_condition,
                    request.origin,
                    request.allergens,
                )?;
                profile.active = request.active;
                profile.validate()?;
                profile
            }
        };
        let saved = self
            .writer
            .save_food_product_profile(&profile, idempotency_key)
            .await?;
        Ok(food_product_profile_dto(saved))
    }

    async fn food_extension_enabled(&self, tenant_id: TenantId) -> Result<bool, AppError> {
        Ok(self
            .repository
            .settings(tenant_id)
            .await?
            .into_iter()
            .find(|setting| setting.setting_key == FOOD_EXTENSION_SETTING_KEY)
            .and_then(|setting| setting.value.as_bool())
            .unwrap_or(false))
    }

    pub fn options(&self) -> FoundationOptionsDto {
        FoundationOptionsDto {
            costing_methods: vec!["moving_average", "monthly_average", "fifo", "specific"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            dictionary_types: DictionaryType::ALL
                .iter()
                .map(|kind| kind.as_str().to_string())
                .collect(),
            employee_roles: EmployeeRole::ALL
                .iter()
                .map(|role| role.as_str().to_string())
                .collect(),
            industry_extensions: vec![
                IndustryExtensionOptionDto {
                    code: "food".into(),
                    name: "食品行业扩展".into(),
                    enabled_by_default: false,
                },
                IndustryExtensionOptionDto {
                    code: "custom_attributes".into(),
                    name: "自定义属性扩展".into(),
                    enabled_by_default: true,
                },
            ],
        }
    }
}

fn ensure_unique_code(
    items: &[impl CodeIdentifier],
    id: Uuid,
    code: &str,
    label: &str,
    allow_exact_duplicate_for_replay: bool,
) -> Result<(), AppError> {
    if items.iter().any(|item| {
        item.identifier() != id
            && item.code().eq_ignore_ascii_case(code)
            && !(allow_exact_duplicate_for_replay && item.code() == code)
    }) {
        return Err(AppError::validation(format!("{label}已存在")));
    }
    Ok(())
}

trait CodeIdentifier {
    fn identifier(&self) -> Uuid;
    fn code(&self) -> &str;
}
impl CodeIdentifier for Department {
    fn identifier(&self) -> Uuid {
        self.id.as_uuid()
    }
    fn code(&self) -> &str {
        &self.code
    }
}
impl CodeIdentifier for Employee {
    fn identifier(&self) -> Uuid {
        self.id.as_uuid()
    }
    fn code(&self) -> &str {
        &self.code
    }
}
impl CodeIdentifier for UnitGroup {
    fn identifier(&self) -> Uuid {
        self.id.as_uuid()
    }
    fn code(&self) -> &str {
        &self.code
    }
}
impl CodeIdentifier for DictionaryEntry {
    fn identifier(&self) -> Uuid {
        self.id.as_uuid()
    }
    fn code(&self) -> &str {
        &self.code
    }
}

fn company_dto(company: CompanyProfile) -> CompanyDto {
    CompanyDto {
        tenant_id: company.tenant_id.as_uuid(),
        name: company.name,
        short_name: company.short_name,
        unified_social_credit_code: company.unified_social_credit_code,
        contact_name: company.contact_name,
        phone: company.phone,
        email: company.email,
        address: company.address,
        invoice_title: company.invoice_title,
        tax_number: company.tax_number,
        invoice_address: company.invoice_address,
        invoice_phone: company.invoice_phone,
        invoice_email: company.invoice_email,
        bank_name: company.bank_name,
        bank_account_name: company.bank_account_name,
        bank_account_no: company.bank_account_no,
        remark: company.remark,
        created_at: company.created_at,
        updated_at: company.updated_at,
    }
}

fn food_product_profile_dto(profile: FoodProductProfile) -> FoodProductProfileDto {
    FoodProductProfileDto {
        id: profile.id,
        product_id: profile.product_id.as_uuid(),
        shelf_life_days: profile.shelf_life_days,
        capabilities: profile.capabilities,
        storage_condition: profile.storage_condition,
        origin: profile.origin,
        allergens: profile.allergens,
        active: profile.active,
        updated_at: profile.updated_at,
    }
}

fn food_capability_catalog() -> Vec<FoodCapabilityDto> {
    vec![
        FoodCapabilityDto {
            code: "track_batch".into(),
            name: "批次管理".into(),
            description: "为后续批次库存与追溯单据预留能力，当前不改变通用库存流水结构。".into(),
        },
        FoodCapabilityDto {
            code: "track_expiry".into(),
            name: "效期管理".into(),
            description: "记录保质期并为后续效期预警与出库校验预留能力。".into(),
        },
        FoodCapabilityDto {
            code: "require_origin".into(),
            name: "产地必填".into(),
            description: "启用后食品档案必须维护产地。".into(),
        },
        FoodCapabilityDto {
            code: "require_quarantine".into(),
            name: "检疫要求".into(),
            description: "为后续检疫单据和入库审核预留能力。".into(),
        },
    ]
}

fn employee_dto(employee: Employee) -> EmployeeDto {
    EmployeeDto {
        id: employee.id.as_uuid(),
        department_id: employee.department_id.map(|id| id.as_uuid()),
        code: employee.code,
        name: employee.name,
        roles: employee.roles,
        phone: employee.phone,
        active: employee.active,
    }
}

fn unit_group_dto(group: UnitGroup, units: Vec<UnitGroupUnit>) -> UnitGroupDto {
    UnitGroupDto {
        id: group.id.as_uuid(),
        code: group.code,
        name: group.name,
        active: group.active,
        units: units
            .into_iter()
            .map(|unit| UnitGroupUnitDto {
                id: Some(unit.id),
                name: unit.name,
                factor_to_base: unit.factor_to_base,
                is_base: unit.is_base,
                active: unit.active,
            })
            .collect(),
    }
}
