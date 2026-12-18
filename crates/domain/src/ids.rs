use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use uuid::Uuid;

macro_rules! typed_id {
    ($name:ident) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            pub fn from_uuid(value: Uuid) -> Self {
                Self(value)
            }

            pub fn as_uuid(self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Ok(Self(Uuid::parse_str(value)?))
            }
        }

        impl From<Uuid> for $name {
            fn from(value: Uuid) -> Self {
                Self(value)
            }
        }
    };
}

typed_id!(TenantId);
typed_id!(UserId);
typed_id!(ProductId);
typed_id!(CategoryId);
typed_id!(ProductUnitId);
typed_id!(ProductBarcodeId);
typed_id!(ScaleDeviceId);
typed_id!(ProductScaleCodeId);
typed_id!(AliasId);
typed_id!(ProductPartnerLinkId);
typed_id!(WarehouseId);
typed_id!(PartnerId);
typed_id!(PurchaseOrderId);
typed_id!(PurchaseOrderLineId);
typed_id!(SalesOrderId);
typed_id!(SalesOrderLineId);
typed_id!(StockMovementId);
typed_id!(OutboxEventId);
typed_id!(SessionId);
typed_id!(AuditLogId);
typed_id!(DepartmentId);
typed_id!(EmployeeId);
typed_id!(UnitGroupId);
typed_id!(DictionaryEntryId);
typed_id!(OpeningBalanceId);
typed_id!(OpeningInitializationId);
typed_id!(IndustryExtensionId);
typed_id!(PriceStrategyId);
typed_id!(GoodsId);
typed_id!(SkuId);
typed_id!(SkuUnitId);
typed_id!(WarehouseScopeId);
typed_id!(ExternalMappingId);
typed_id!(UnitId);
typed_id!(StockId);
typed_id!(StockFlowId);
typed_id!(StockCostFlowId);
typed_id!(StockBillId);
typed_id!(StockBillDetailId);
typed_id!(StockReservationId);
typed_id!(StockReservationEventId);
typed_id!(CostLayerId);
typed_id!(AccountingPeriodId);
typed_id!(AlertId);
typed_id!(CostingMethodChangeId);
typed_id!(MonthEndClosingId);
typed_id!(MonthEndAdjustmentId);
typed_id!(ImportBatchId);
typed_id!(ImportStagingId);
typed_id!(ImportSourceDocumentId);
typed_id!(PriceListId);
typed_id!(PriceListItemId);
typed_id!(OrderPriceSnapshotId);
typed_id!(BomId);
typed_id!(BomItemId);
typed_id!(SerialNumberId);
typed_id!(AttributeDefinitionId);
typed_id!(GoodsAttributeValueId);
typed_id!(ReconciliationRunId);
typed_id!(ReconciliationAlertId);
