use std::{collections::BTreeSet, str::FromStr, sync::Arc};

use jxc_contracts::{
    IssueSerialNumbersRequest, Page as ContractPage, RegisterSerialNumbersRequest,
    ReturnSerialNumbersRequest, SerialNumberDto,
};
use jxc_domain::*;

use crate::{ActorContext, AppError, require_admin};

pub struct SerialNumberService {
    repo: Arc<dyn SerialNumberRepository>,
    goods: Arc<dyn GoodsRepository>,
}

impl SerialNumberService {
    pub fn new(repo: Arc<dyn SerialNumberRepository>, goods: Arc<dyn GoodsRepository>) -> Self {
        Self { repo, goods }
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        sku_id: Option<&str>,
        warehouse_id: Option<&str>,
        status: Option<&str>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<ContractPage<SerialNumberDto>, AppError> {
        let sku_id = parse_optional_uuid(sku_id, "SKU ID")?;
        let warehouse_id = parse_optional_uuid(warehouse_id, "仓库 ID")?;
        let status = match status.filter(|value| !value.trim().is_empty()) {
            Some(value) => Some(
                SerialNumberStatus::parse(value)
                    .ok_or_else(|| AppError::validation("序列号状态无效"))?,
            ),
            None => None,
        };
        let limit = limit.unwrap_or(50).clamp(1, 200);
        let offset = offset.unwrap_or(0).max(0);
        let page = self
            .repo
            .list(
                actor.tenant_id,
                sku_id.map(Into::into),
                warehouse_id.map(Into::into),
                status,
                limit,
                offset,
            )
            .await?;
        Ok(ContractPage::new(
            page.items.iter().map(to_dto).collect(),
            page.total,
            limit,
            offset,
        ))
    }

    pub async fn register(
        &self,
        actor: ActorContext,
        request: RegisterSerialNumbersRequest,
    ) -> Result<Vec<SerialNumberDto>, AppError> {
        require_admin(actor.role)?;
        let sku_id: SkuId = parse_uuid(&request.sku_id, "SKU ID")?.into();
        self.goods
            .find_sku(actor.tenant_id, sku_id)
            .await?
            .ok_or_else(|| AppError::not_found("SKU 不存在"))?;
        let warehouse_id: WarehouseId = parse_uuid(&request.warehouse_id, "仓库 ID")?.into();
        let cost_layer_id = parse_optional_uuid(request.cost_layer_id.as_deref(), "成本层 ID")?
            .map(CostLayerId::from);
        let mut seen = BTreeSet::new();
        let mut serials = Vec::with_capacity(request.serial_numbers.len());
        for value in request.serial_numbers {
            let serial_no = value.trim().to_string();
            if serial_no.is_empty() {
                return Err(AppError::validation("序列号不能为空"));
            }
            if !seen.insert(serial_no.clone()) {
                return Err(AppError::conflict("本次登记存在重复序列号"));
            }
            if self
                .repo
                .find_by_no(actor.tenant_id, &serial_no)
                .await?
                .is_some()
            {
                return Err(AppError::conflict(format!("序列号 {serial_no} 已存在")));
            }
            serials.push(SerialNumber::new(
                actor.tenant_id,
                sku_id,
                warehouse_id,
                serial_no,
                cost_layer_id,
                request.remark.clone(),
            )?);
        }
        if serials.is_empty() {
            return Err(AppError::validation("至少登记一个序列号"));
        }
        self.repo.create_many(&serials).await?;
        Ok(serials.iter().map(to_dto).collect())
    }

    pub async fn issue(
        &self,
        actor: ActorContext,
        request: IssueSerialNumbersRequest,
    ) -> Result<Vec<SerialNumberDto>, AppError> {
        require_admin(actor.role)?;
        let cost_layer_id = parse_optional_uuid(request.cost_layer_id.as_deref(), "成本层 ID")?
            .map(CostLayerId::from);
        let mut updated = Vec::new();
        for serial_no in request.serial_numbers {
            let mut serial = self.load(actor.tenant_id, &serial_no).await?;
            serial.issue(
                cost_layer_id,
                request.reference_type.clone(),
                request.reference_id.clone(),
            )?;
            self.repo.update(&serial).await?;
            updated.push(serial);
        }
        if updated.is_empty() {
            return Err(AppError::validation("至少选择一个序列号"));
        }
        Ok(updated.iter().map(to_dto).collect())
    }

    pub async fn return_to_stock(
        &self,
        actor: ActorContext,
        request: ReturnSerialNumbersRequest,
    ) -> Result<Vec<SerialNumberDto>, AppError> {
        require_admin(actor.role)?;
        let mut updated = Vec::new();
        for serial_no in request.serial_numbers {
            let mut serial = self.load(actor.tenant_id, &serial_no).await?;
            serial.return_to_stock(request.reference_type.clone(), request.reference_id.clone())?;
            self.repo.update(&serial).await?;
            updated.push(serial);
        }
        if updated.is_empty() {
            return Err(AppError::validation("至少选择一个序列号"));
        }
        Ok(updated.iter().map(to_dto).collect())
    }

    async fn load(&self, tenant_id: TenantId, serial_no: &str) -> Result<SerialNumber, AppError> {
        self.repo
            .find_by_no(tenant_id, serial_no.trim())
            .await?
            .ok_or_else(|| AppError::not_found("序列号不存在"))
    }
}

fn parse_uuid(value: &str, label: &str) -> Result<uuid::Uuid, AppError> {
    uuid::Uuid::from_str(value)
        .map_err(|_| AppError::from(DomainError::validation(format!("{label}格式无效"))))
}

fn parse_optional_uuid(value: Option<&str>, label: &str) -> Result<Option<uuid::Uuid>, AppError> {
    value
        .filter(|value| !value.trim().is_empty())
        .map(|value| parse_uuid(value, label))
        .transpose()
}

fn to_dto(serial: &SerialNumber) -> SerialNumberDto {
    SerialNumberDto {
        id: serial.id.to_string(),
        serial_no: serial.serial_no.clone(),
        sku_id: serial.sku_id.to_string(),
        warehouse_id: serial.warehouse_id.to_string(),
        cost_layer_id: serial.cost_layer_id.map(|id| id.to_string()),
        status: serial.status.as_str().into(),
        reference_type: serial.reference_type.clone(),
        reference_id: serial.reference_id.clone(),
        remark: serial.remark.clone(),
        created_at: serial.created_at.to_rfc3339(),
    }
}
