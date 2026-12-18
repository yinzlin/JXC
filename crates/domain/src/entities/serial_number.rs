use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{CostLayerId, DomainError, SerialNumberId, SkuId, TenantId, WarehouseId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialNumberStatus {
    InStock,
    Shipped,
    Blocked,
}

impl SerialNumberStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InStock => "in_stock",
            Self::Shipped => "shipped",
            Self::Blocked => "blocked",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "in_stock" => Some(Self::InStock),
            "shipped" => Some(Self::Shipped),
            "blocked" => Some(Self::Blocked),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SerialNumber {
    pub id: SerialNumberId,
    pub tenant_id: TenantId,
    pub sku_id: SkuId,
    pub warehouse_id: WarehouseId,
    pub serial_no: String,
    pub cost_layer_id: Option<CostLayerId>,
    pub status: SerialNumberStatus,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub remark: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl SerialNumber {
    pub fn new(
        tenant_id: TenantId,
        sku_id: SkuId,
        warehouse_id: WarehouseId,
        serial_no: String,
        cost_layer_id: Option<CostLayerId>,
        remark: Option<String>,
    ) -> Result<Self, DomainError> {
        let serial_no = serial_no.trim().to_string();
        if !(1..=64).contains(&serial_no.chars().count()) {
            return Err(DomainError::validation("序列号必须为 1–64 个字符"));
        }
        let remark = remark
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        if remark
            .as_ref()
            .is_some_and(|value| value.chars().count() > 500)
        {
            return Err(DomainError::validation("序列号备注不能超过 500 个字符"));
        }
        let now = Utc::now();
        Ok(Self {
            id: SerialNumberId::new(),
            tenant_id,
            sku_id,
            warehouse_id,
            serial_no,
            cost_layer_id,
            status: SerialNumberStatus::InStock,
            reference_type: None,
            reference_id: None,
            remark,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn issue(
        &mut self,
        requested_layer: Option<CostLayerId>,
        reference_type: String,
        reference_id: String,
    ) -> Result<(), DomainError> {
        if self.status != SerialNumberStatus::InStock {
            return Err(DomainError::conflict("序列号当前状态不允许出库"));
        }
        if let Some(bound) = self.cost_layer_id {
            let Some(requested) = requested_layer else {
                return Err(DomainError::validation(
                    "个别计价序列号出库必须指定对应成本层",
                ));
            };
            if bound != requested {
                return Err(DomainError::conflict("序列号绑定成本层与出库成本层不一致"));
            }
        }
        self.status = SerialNumberStatus::Shipped;
        self.reference_type = Some(normalize_reference(reference_type)?);
        self.reference_id = Some(normalize_reference(reference_id)?);
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn return_to_stock(
        &mut self,
        reference_type: String,
        reference_id: String,
    ) -> Result<(), DomainError> {
        if self.status != SerialNumberStatus::Shipped {
            return Err(DomainError::conflict("仅已出库序列号可以退回入库"));
        }
        self.status = SerialNumberStatus::InStock;
        self.reference_type = Some(normalize_reference(reference_type)?);
        self.reference_id = Some(normalize_reference(reference_id)?);
        self.updated_at = Utc::now();
        Ok(())
    }
}

fn normalize_reference(value: String) -> Result<String, DomainError> {
    let value = value.trim().to_string();
    if value.is_empty() || value.chars().count() > 128 {
        return Err(DomainError::validation("序列号单据引用必须为 1–128 个字符"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn serial(layer: Option<CostLayerId>) -> SerialNumber {
        SerialNumber::new(
            TenantId::new(),
            SkuId::new(),
            WarehouseId::new(),
            "SN-001".into(),
            layer,
            None,
        )
        .unwrap()
    }

    #[test]
    fn issue_requires_matching_specific_cost_layer() {
        let layer = CostLayerId::from(Uuid::now_v7());
        let mut target = serial(Some(layer));
        let error = target
            .issue(None, "sales_bill".into(), "bill-1".into())
            .unwrap_err();
        assert!(error.to_string().contains("必须指定对应成本层"));
        let other = CostLayerId::from(Uuid::now_v7());
        assert!(
            target
                .issue(Some(other), "sales_bill".into(), "bill-1".into())
                .is_err()
        );
        target
            .issue(Some(layer), "sales_bill".into(), "bill-1".into())
            .unwrap();
        assert_eq!(target.status, SerialNumberStatus::Shipped);
    }

    #[test]
    fn shipped_serial_cannot_be_issued_twice_and_can_return() {
        let mut target = serial(None);
        target
            .issue(None, "sales_bill".into(), "bill-1".into())
            .unwrap();
        assert!(
            target
                .issue(None, "sales_bill".into(), "bill-2".into())
                .is_err()
        );
        target
            .return_to_stock("return_bill".into(), "bill-2".into())
            .unwrap();
        assert_eq!(target.status, SerialNumberStatus::InStock);
        assert_eq!(target.reference_type.as_deref(), Some("return_bill"));
    }
}
