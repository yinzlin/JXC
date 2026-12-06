use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{DomainError, Qty4, SkuId, StockId, StockReservationId, TenantId, WarehouseId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReservationStatus {
    Active,
    Released,
    Consumed,
}

impl ReservationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Released => "released",
            Self::Consumed => "consumed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "released" => Some(Self::Released),
            "consumed" => Some(Self::Consumed),
            _ => None,
        }
    }
}

/// A reservation owns a positive quantity of the stock row's reserved amount.
/// `remaining` decreases on both release and consumption; a terminal status
/// is reached exactly when the remaining quantity becomes zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockReservation {
    pub id: StockReservationId,
    pub tenant_id: TenantId,
    pub stock_id: StockId,
    pub warehouse_id: WarehouseId,
    pub sku_id: SkuId,
    pub batch_no: String,
    pub source_type: String,
    pub source_id: String,
    pub quantity: Qty4,
    pub remaining: Qty4,
    pub status: ReservationStatus,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl StockReservation {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: TenantId,
        stock_id: StockId,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
        batch_no: impl Into<String>,
        source_type: impl Into<String>,
        source_id: impl Into<String>,
        quantity: Qty4,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if quantity.raw() <= 0 {
            return Err(DomainError::validation("预占数量必须大于 0"));
        }
        let source_type = source_type.into();
        let source_id = source_id.into();
        if source_type.trim().is_empty() || source_id.trim().is_empty() {
            return Err(DomainError::validation("预占来源不能为空"));
        }
        let batch_no = batch_no.into();
        if batch_no.chars().count() > 64 {
            return Err(DomainError::validation("批次号不能超过 64 个字符"));
        }
        Ok(Self {
            id: StockReservationId::new(),
            tenant_id,
            stock_id,
            warehouse_id,
            sku_id,
            batch_no,
            source_type,
            source_id,
            quantity,
            remaining: quantity,
            status: ReservationStatus::Active,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn apply_release(&mut self, quantity: Qty4) -> Result<(), DomainError> {
        self.reduce(quantity, ReservationStatus::Released)
    }

    pub fn apply_consumption(&mut self, quantity: Qty4) -> Result<(), DomainError> {
        self.reduce(quantity, ReservationStatus::Consumed)
    }

    fn reduce(
        &mut self,
        quantity: Qty4,
        terminal_status: ReservationStatus,
    ) -> Result<(), DomainError> {
        if self.status != ReservationStatus::Active {
            return Err(DomainError::InvalidState {
                actual: self.status.as_str().into(),
                expected: "active".into(),
            });
        }
        if quantity.raw() <= 0 {
            return Err(DomainError::validation("预占变更数量必须大于 0"));
        }
        if quantity > self.remaining {
            return Err(DomainError::validation(format!(
                "预占变更数量 {} 超过剩余预占量 {}",
                quantity, self.remaining
            )));
        }
        self.remaining = self.remaining.checked_sub(quantity)?;
        if self.remaining.raw() == 0 {
            self.status = terminal_status;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn qty(value: &str) -> Qty4 {
        value.parse().unwrap()
    }

    fn reservation(quantity: &str) -> StockReservation {
        StockReservation::new(
            TenantId::new(),
            StockId::new(),
            WarehouseId::new(),
            SkuId::new(),
            "",
            "sales_order",
            "order-1",
            quantity.parse().unwrap(),
            Utc::now(),
        )
        .unwrap()
    }

    #[test]
    fn partial_release_keeps_reservation_active_until_fully_released() {
        let mut reservation = reservation("10");
        reservation.apply_release(qty("4")).unwrap();
        assert_eq!(reservation.remaining.to_string(), "6.0000");
        assert_eq!(reservation.status, ReservationStatus::Active);

        reservation.apply_release(qty("6")).unwrap();
        assert_eq!(reservation.remaining, Qty4::ZERO);
        assert_eq!(reservation.status, ReservationStatus::Released);
        assert!(reservation.apply_release(qty("1")).is_err());
    }

    #[test]
    fn consumption_cannot_exceed_remaining_and_closed_reservation_is_terminal() {
        let mut reservation = reservation("5");
        assert!(reservation.apply_consumption(qty("6")).is_err());
        reservation.apply_consumption(qty("2")).unwrap();
        assert_eq!(reservation.remaining.to_string(), "3.0000");
        reservation.apply_release(qty("3")).unwrap();
        assert_eq!(reservation.status, ReservationStatus::Released);
        assert!(reservation.apply_consumption(qty("1")).is_err());
    }
}
