use serde::{Deserialize, Serialize};

use crate::{DomainError, Money4, Price6, Qty4};

/// Mutable per-warehouse/SKU/batch cost snapshot. Persistence is responsible
/// for locking and version checks; this type contains no database logic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostBalance {
    pub quantity: Qty4,
    pub total_amount: Money4,
    pub avg_cost: Price6,
    pub version: i64,
}

impl CostBalance {
    pub fn new(quantity: Qty4, total_amount: Money4, avg_cost: Price6) -> Self {
        Self {
            quantity,
            total_amount,
            avg_cost,
            version: 0,
        }
    }

    pub fn empty() -> Self {
        Self {
            quantity: Qty4::ZERO,
            total_amount: Money4::ZERO,
            avg_cost: Price6::ZERO,
            version: 0,
        }
    }

    pub fn available_quantity(&self, reserved: Qty4) -> Result<Qty4, DomainError> {
        self.quantity.checked_sub(reserved)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostMovement {
    pub quantity: Qty4,
    pub unit_cost: Price6,
    pub amount: Money4,
    pub estimated: bool,
}

pub struct MovingAverageCosting;

impl MovingAverageCosting {
    /// Receipts are valued at the actual unit cost. A zero-quantity balance is
    /// reset before calculating the new average, so old rounding residue can
    /// never contaminate a new stock cycle.
    pub fn receive(
        balance: CostBalance,
        quantity: Qty4,
        unit_cost: Price6,
    ) -> Result<(CostBalance, CostMovement), DomainError> {
        if quantity.raw() <= 0 {
            return Err(DomainError::validation("入库数量必须大于 0"));
        }
        unit_cost.require_non_negative()?;
        let previous_qty = if balance.quantity.raw() == 0 {
            Qty4::ZERO
        } else {
            balance.quantity
        };
        let previous_amount = if previous_qty.raw() == 0 {
            Money4::ZERO
        } else {
            balance.total_amount
        };
        let receipt_amount = Money4::from_qty_and_price(quantity, unit_cost)?;
        let new_qty = previous_qty.checked_add(quantity)?;
        let new_amount = previous_amount.checked_add(receipt_amount)?;
        let avg_cost = Price6::from_amount_and_qty(new_amount, new_qty)?;
        Ok((
            CostBalance {
                quantity: new_qty,
                total_amount: new_amount,
                avg_cost,
                version: balance.version.saturating_add(1),
            },
            CostMovement {
                quantity,
                unit_cost,
                amount: receipt_amount,
                estimated: false,
            },
        ))
    }

    /// Shipments use the current warehouse average. When this is the final
    /// quantity, all remaining amount is carried out and the balance is forced
    /// to zero; this removes rounding tails.
    pub fn issue(
        balance: CostBalance,
        quantity: Qty4,
        allow_negative: bool,
        latest_receipt_cost: Option<Price6>,
    ) -> Result<(CostBalance, CostMovement), DomainError> {
        Self::issue_inner(balance, quantity, allow_negative, latest_receipt_cost, None)
    }

    /// Issue at a documented source cost (for example a purchase return).
    /// Final-quantity tail clearing remains controlled by `issue_inner`.
    pub fn issue_at_source_cost(
        balance: CostBalance,
        quantity: Qty4,
        source_cost: Price6,
    ) -> Result<(CostBalance, CostMovement), DomainError> {
        Self::issue_inner(balance, quantity, false, None, Some(source_cost))
    }

    /// Reverse one original posting at its exact historical cost amount.
    /// `direction` is the reverse posting direction: In/Out for quantity
    /// movements, Adjust for the signed cost delta. Later-consumption guards
    /// live in the repository; this function only enforces arithmetic sanity.
    pub fn reverse_exact(
        balance: CostBalance,
        direction: crate::BillDirection,
        quantity: Qty4,
        original_amount: Money4,
    ) -> Result<(CostBalance, CostMovement), DomainError> {
        // `original_amount` follows the cost-flow storage convention: inbound
        // and outbound amounts are positive; adjust amounts are signed.
        // Reversing an original outbound posts In and restores its cost;
        // reversing an original receipt posts Out and removes its cost.
        let (new_qty, new_amount) = match direction {
            crate::BillDirection::In => (
                balance.quantity.checked_add(quantity)?,
                balance.total_amount.checked_add(original_amount)?,
            ),
            crate::BillDirection::Out => {
                let new_qty = balance.quantity.checked_sub(quantity)?;
                let new_amount = balance.total_amount.checked_sub(original_amount)?;
                if new_qty.raw() < 0 {
                    return Err(DomainError::conflict(
                        "后续库存消耗已使原入库无法按原成本回冲，请先反审核后续单据",
                    ));
                }
                (new_qty, new_amount)
            }
            crate::BillDirection::Adjust => {
                let new_amount = balance.total_amount.checked_sub(original_amount)?;
                if new_amount.raw() < 0 {
                    return Err(DomainError::conflict("成本调整回冲后库存金额为负"));
                }
                (balance.quantity, new_amount)
            }
            crate::BillDirection::Mixed => {
                return Err(DomainError::validation("混合方向不能直接回冲"));
            }
        };
        if new_qty.raw() == 0 && new_amount.raw() != 0 {
            return Err(DomainError::conflict(
                "反审核后数量为零但金额不为零，请先处理后续成本差异",
            ));
        }
        let avg_cost = if new_qty.raw() > 0 {
            Price6::from_amount_and_qty(new_amount, new_qty)?
        } else {
            Price6::ZERO
        };
        let unit_cost = if quantity.raw() > 0 {
            let absolute_amount = Money4::from_raw(original_amount.raw().abs());
            Price6::from_amount_and_qty(absolute_amount, quantity)?
        } else {
            avg_cost
        };
        let movement_amount = match direction {
            // Reverse-outbound posts In and restores positive cost.
            crate::BillDirection::In => original_amount,
            // Reverse-receipt posts Out; its cost-flow amount stays positive
            // because reconciliation applies the direction sign.
            crate::BillDirection::Out => original_amount,
            // Adjustments are signed and must be negated.
            _ => Money4::ZERO.checked_sub(original_amount)?,
        };
        Ok((
            CostBalance {
                quantity: new_qty,
                total_amount: new_amount,
                avg_cost,
                version: balance.version.saturating_add(1),
            },
            CostMovement {
                quantity,
                unit_cost,
                amount: movement_amount,
                estimated: false,
            },
        ))
    }

    fn issue_inner(
        balance: CostBalance,
        quantity: Qty4,
        allow_negative: bool,
        latest_receipt_cost: Option<Price6>,
        source_cost: Option<Price6>,
    ) -> Result<(CostBalance, CostMovement), DomainError> {
        if quantity.raw() <= 0 {
            return Err(DomainError::validation("出库数量必须大于 0"));
        }
        if balance.quantity.raw() < quantity.raw() && !allow_negative {
            return Err(DomainError::InsufficientStock {
                available: balance.quantity.to_string(),
                requested: quantity.to_string(),
            });
        }

        let is_final = quantity == balance.quantity && source_cost.is_none();
        if is_final {
            let amount = balance.total_amount;
            let unit_cost = if quantity.raw() == 0 {
                Price6::ZERO
            } else if amount.raw() == 0 {
                balance.avg_cost
            } else {
                Price6::from_amount_and_qty(amount, quantity)?
            };
            return Ok((
                CostBalance {
                    quantity: Qty4::ZERO,
                    total_amount: Money4::ZERO,
                    avg_cost: Price6::ZERO,
                    version: balance.version.saturating_add(1),
                },
                CostMovement {
                    quantity,
                    unit_cost,
                    amount,
                    estimated: false,
                },
            ));
        }

        let estimated = source_cost.is_none() && balance.quantity.raw() <= 0;
        let unit_cost = source_cost.unwrap_or(if estimated {
            latest_receipt_cost.unwrap_or(Price6::ZERO)
        } else {
            balance.avg_cost
        });
        let amount = Money4::from_qty_and_price(quantity, unit_cost)?;
        let new_qty = balance.quantity.checked_sub(quantity)?;
        let new_amount = balance.total_amount.checked_sub(amount)?;
        if new_qty.raw() == 0 && new_amount.raw() != 0 {
            return Err(DomainError::conflict(
                "库存数量归零但金额未清零，必须由最后一笔出库承担尾差",
            ));
        }
        Ok((
            CostBalance {
                quantity: new_qty,
                total_amount: new_amount,
                avg_cost: balance.avg_cost,
                version: balance.version.saturating_add(1),
            },
            CostMovement {
                quantity,
                unit_cost,
                amount,
                estimated,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn qty(value: &str) -> Qty4 {
        value.parse().unwrap()
    }

    fn price(value: &str) -> Price6 {
        value.parse().unwrap()
    }

    #[test]
    fn warehouses_and_receipts_form_average_cost() {
        let balance = CostBalance::empty();
        let (balance, _) =
            MovingAverageCosting::receive(balance, qty("10"), price("2.00")).unwrap();
        assert_eq!(balance.total_amount, "20.0000".parse::<Money4>().unwrap());
        let (balance, movement) =
            MovingAverageCosting::receive(balance, qty("10"), price("4.00")).unwrap();
        assert_eq!(balance.avg_cost, price("3.00"));
        assert_eq!(balance.total_amount.raw(), 600_000);
        assert_eq!(movement.amount.raw(), 400_000);

        let (balance, issued) =
            MovingAverageCosting::issue(balance, qty("5"), false, None).unwrap();
        assert_eq!(issued.amount.raw(), 150_000);
        assert_eq!(balance.quantity, qty("15"));
        assert_eq!(balance.total_amount.raw(), 450_000);
    }

    #[test]
    fn final_issue_clears_rounding_tail() {
        let balance = CostBalance::new(qty("0.0003"), Money4::from_raw(1), price("3.333333"));
        let (balance, issued) =
            MovingAverageCosting::issue(balance, qty("0.0003"), false, None).unwrap();
        assert_eq!(issued.amount.raw(), 1);
        assert_eq!(balance.quantity, Qty4::ZERO);
        assert_eq!(balance.total_amount, Money4::ZERO);
        assert_eq!(balance.avg_cost, Price6::ZERO);
    }

    #[test]
    fn rejects_overshipment_unless_negative_stock_is_allowed() {
        let balance = CostBalance::new(qty("1"), Money4::from_raw(10_000), price("1"));
        assert!(MovingAverageCosting::issue(balance, qty("2"), false, None).is_err());
        let (negative, movement) =
            MovingAverageCosting::issue(balance, qty("2"), true, Some(price("1.2"))).unwrap();
        assert_eq!(negative.quantity, qty("-1"));
        // Existing stock retains its average; only a zero/negative opening
        // balance requires a fully estimated issue. Partial estimation is
        // handled by the persistence ledger when splitting the excess qty.
        assert!(!movement.estimated);

        let empty = CostBalance::empty();
        let (_, estimated) =
            MovingAverageCosting::issue(empty, qty("1"), true, Some(price("1.2"))).unwrap();
        assert!(estimated.estimated);
    }

    #[test]
    fn documented_source_cost_overrides_current_average_for_return() {
        let balance = CostBalance::new(qty("10"), Money4::from_raw(100_000), price("1"));
        let (balance, movement) =
            MovingAverageCosting::issue_at_source_cost(balance, qty("2"), price("2.5")).unwrap();
        assert_eq!(movement.amount.raw(), 50_000);
        assert_eq!(balance.quantity, qty("8"));
        assert_eq!(balance.total_amount.raw(), 50_000);
        assert_eq!(balance.avg_cost, price("1"));
    }

    #[test]
    fn zero_stock_receipt_starts_new_cost_cycle() {
        let balance = CostBalance::new(Qty4::ZERO, Money4::from_raw(99), price("9.99"));
        let (balance, _) = MovingAverageCosting::receive(balance, qty("1"), price("2.5")).unwrap();
        assert_eq!(balance.total_amount.raw(), 25_000);
        assert_eq!(balance.avg_cost, price("2.5"));
    }
}
