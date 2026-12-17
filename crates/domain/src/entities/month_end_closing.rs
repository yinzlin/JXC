use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    DomainError, Money4, MonthEndClosingId, Price6, Qty4, SkuId, StockCostFlowId, TenantId, UserId,
    WarehouseId,
};

/// 月末调整流水在 `stock_flows.reference_type` 中使用的来源类型。
pub const MONTH_END_REFERENCE_TYPE: &str = "month_end_close";

/// 月结单状态。计算后为 `calculated`，复核后为 `reviewed`，锁定后为
/// `locked`；反结账把原单置为 `reopened`，同一期间可再生成新单。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonthEndClosingStatus {
    Calculated,
    Reviewed,
    Locked,
    Reopened,
}

impl MonthEndClosingStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Calculated => "calculated",
            Self::Reviewed => "reviewed",
            Self::Locked => "locked",
            Self::Reopened => "reopened",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "calculated" => Some(Self::Calculated),
            "reviewed" => Some(Self::Reviewed),
            "locked" => Some(Self::Locked),
            "reopened" => Some(Self::Reopened),
            _ => None,
        }
    }
}

/// 月结计算所需的单笔暂估出库流水。
#[derive(Debug, Clone, PartialEq)]
pub struct MonthlyIssueInput {
    pub cost_flow_id: StockCostFlowId,
    pub quantity: Qty4,
    pub provisional_amount: Money4,
}

/// 月末仍结存的批次，用于把各批次单价调整到同一个月末加权价。
#[derive(Debug, Clone, PartialEq)]
pub struct MonthEndBatchBalance {
    pub batch_no: String,
    pub quantity: Qty4,
    pub average_cost: Price6,
}

/// 月结计算的输入：期初结存 + 本期入库 + 本期成本调整 + 本期暂估出库。
#[derive(Debug, Clone, PartialEq)]
pub struct MonthlyAverageInput {
    pub opening_quantity: Qty4,
    pub opening_amount: Money4,
    pub receipt_quantity: Qty4,
    pub receipt_amount: Money4,
    pub period_adjustment_amount: Money4,
    pub issues: Vec<MonthlyIssueInput>,
}

/// 单笔暂估出库到月末加权价的差异。`adjustment_amount` 正数表示出库成本调增，
/// 对应结存金额反向调减；原流水 ID 被保留用于追溯，不改写原流水。
#[derive(Debug, Clone, PartialEq)]
pub struct MonthlyIssueAdjustment {
    pub cost_flow_id: StockCostFlowId,
    pub quantity: Qty4,
    pub provisional_unit_cost: Price6,
    pub provisional_amount: Money4,
    pub final_unit_cost: Price6,
    pub final_amount: Money4,
    pub adjustment_amount: Money4,
}

/// 全月一次加权平均计算结果。最后一笔出库承担除算尾差，保证
/// 最终出库金额之和 + 期末金额 = 可供发出金额。
#[derive(Debug, Clone, PartialEq)]
pub struct MonthlyAverageResult {
    pub available_quantity: Qty4,
    pub available_amount: Money4,
    pub final_average_cost: Price6,
    pub issue_quantity: Qty4,
    pub provisional_issue_amount: Money4,
    pub final_issue_amount: Money4,
    pub ending_quantity: Qty4,
    pub ending_amount_before: Money4,
    pub ending_amount_after: Money4,
    pub inventory_adjustment_amount: Money4,
    pub lines: Vec<MonthlyIssueAdjustment>,
}

pub struct MonthlyAverageCosting;

impl MonthlyAverageCosting {
    /// 按 `(期初金额 + 本期入库金额 + 本期已确认调整) / 可供发出数量`
    /// 计算月末加权单价，并把暂估出库重算为最终成本。
    pub fn close(input: MonthlyAverageInput) -> Result<MonthlyAverageResult, DomainError> {
        let available_quantity = input.opening_quantity.checked_add(input.receipt_quantity)?;
        let available_amount = input
            .opening_amount
            .checked_add(input.receipt_amount)?
            .checked_add(input.period_adjustment_amount)?;
        if available_quantity.raw() <= 0 {
            return Err(DomainError::validation(
                "全月加权计算要求可供发出数量大于 0",
            ));
        }
        if available_amount.is_negative() {
            return Err(DomainError::validation("可供发出金额不能小于 0"));
        }
        let final_average_cost = Price6::from_amount_and_qty(available_amount, available_quantity)?;

        let issue_quantity = Qty4::sum(input.issues.iter().map(|line| line.quantity))?;
        if issue_quantity > available_quantity {
            return Err(DomainError::conflict("月内出库数量超过可供发出数量"));
        }
        let provisional_issue_amount =
            Money4::sum(input.issues.iter().map(|line| line.provisional_amount))?;
        if provisional_issue_amount > available_amount {
            return Err(DomainError::conflict(
                "月内暂估出库金额超过可供发出金额，不能月结",
            ));
        }

        let ending_quantity = available_quantity.checked_sub(issue_quantity)?;
        let ending_amount_after = Money4::from_qty_and_price(ending_quantity, final_average_cost)?;
        let mut remaining_issue_amount = available_amount.checked_sub(ending_amount_after)?;
        if remaining_issue_amount.is_negative() {
            return Err(DomainError::validation("月末加权尾差无法分配"));
        }

        let mut lines = Vec::with_capacity(input.issues.len());
        let last = input.issues.len().saturating_sub(1);
        for (index, issue) in input.issues.into_iter().enumerate() {
            let provisional_unit_cost =
                Price6::from_amount_and_qty(issue.provisional_amount, issue.quantity)?;
            let final_amount = if index == last {
                remaining_issue_amount
            } else {
                let amount = Money4::from_qty_and_price(issue.quantity, final_average_cost)?;
                remaining_issue_amount = remaining_issue_amount.checked_sub(amount)?;
                amount
            };
            let final_unit_cost = Price6::from_amount_and_qty(final_amount, issue.quantity)?;
            let adjustment_amount = final_amount.checked_sub(issue.provisional_amount)?;
            lines.push(MonthlyIssueAdjustment {
                cost_flow_id: issue.cost_flow_id,
                quantity: issue.quantity,
                provisional_unit_cost,
                provisional_amount: issue.provisional_amount,
                final_unit_cost,
                final_amount,
                adjustment_amount,
            });
        }

        let final_issue_amount = Money4::sum(lines.iter().map(|line| line.final_amount))?;
        let ending_amount_before = available_amount.checked_sub(provisional_issue_amount)?;
        let inventory_adjustment_amount = ending_amount_after.checked_sub(ending_amount_before)?;

        Ok(MonthlyAverageResult {
            available_quantity,
            available_amount,
            final_average_cost,
            issue_quantity,
            provisional_issue_amount,
            final_issue_amount,
            ending_quantity,
            ending_amount_before,
            ending_amount_after,
            inventory_adjustment_amount,
            lines,
        })
    }
}

/// 一个期间/仓库/SKU 的月结单。金额和数量均为定点值对象，报告可直接从
/// 聚合列与 `lines` 明细还原，无需回算历史流水。
#[derive(Debug, Clone, PartialEq)]
pub struct MonthEndClosing {
    pub id: MonthEndClosingId,
    pub tenant_id: TenantId,
    pub period: String,
    pub warehouse_id: WarehouseId,
    pub sku_id: SkuId,
    pub status: MonthEndClosingStatus,
    pub opening_quantity: Qty4,
    pub opening_amount: Money4,
    pub receipt_quantity: Qty4,
    pub receipt_amount: Money4,
    pub available_quantity: Qty4,
    pub available_amount: Money4,
    pub final_average_cost: Price6,
    pub issue_quantity: Qty4,
    pub provisional_issue_amount: Money4,
    pub final_issue_amount: Money4,
    pub ending_quantity: Qty4,
    pub ending_amount_before: Money4,
    pub ending_amount_after: Money4,
    pub inventory_adjustment_amount: Money4,
    pub lines: Vec<MonthlyIssueAdjustment>,
    pub calculated_by: UserId,
    pub calculated_at: DateTime<Utc>,
    pub reviewed_by: Option<UserId>,
    pub reviewed_at: Option<DateTime<Utc>>,
    pub locked_by: Option<UserId>,
    pub locked_at: Option<DateTime<Utc>>,
    pub reopened_by: Option<UserId>,
    pub reopened_at: Option<DateTime<Utc>>,
    pub reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl MonthEndClosing {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: TenantId,
        period: String,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
        input: &MonthlyAverageInput,
        result: MonthlyAverageResult,
        calculated_by: UserId,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let period = validate_period(&period)?.to_string();
        Ok(Self {
            id: MonthEndClosingId::new(),
            tenant_id,
            period,
            warehouse_id,
            sku_id,
            status: MonthEndClosingStatus::Calculated,
            opening_quantity: input.opening_quantity,
            opening_amount: input.opening_amount,
            receipt_quantity: input.receipt_quantity,
            receipt_amount: input.receipt_amount,
            available_quantity: result.available_quantity,
            available_amount: result.available_amount,
            final_average_cost: result.final_average_cost,
            issue_quantity: result.issue_quantity,
            provisional_issue_amount: result.provisional_issue_amount,
            final_issue_amount: result.final_issue_amount,
            ending_quantity: result.ending_quantity,
            ending_amount_before: result.ending_amount_before,
            ending_amount_after: result.ending_amount_after,
            inventory_adjustment_amount: result.inventory_adjustment_amount,
            lines: result.lines,
            calculated_by,
            calculated_at: now,
            reviewed_by: None,
            reviewed_at: None,
            locked_by: None,
            locked_at: None,
            reopened_by: None,
            reopened_at: None,
            reason: None,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn review(&self, actor: UserId, now: DateTime<Utc>) -> Result<Self, DomainError> {
        if self.status != MonthEndClosingStatus::Calculated {
            return Err(DomainError::conflict("只有待复核的月结单可以复核"));
        }
        let mut next = self.clone();
        next.status = MonthEndClosingStatus::Reviewed;
        next.reviewed_by = Some(actor);
        next.reviewed_at = Some(now);
        next.updated_at = now;
        Ok(next)
    }

    pub fn lock(&self, actor: UserId, now: DateTime<Utc>) -> Result<Self, DomainError> {
        if self.status != MonthEndClosingStatus::Reviewed {
            return Err(DomainError::conflict("只有已复核的月结单可以锁定"));
        }
        let mut next = self.clone();
        next.status = MonthEndClosingStatus::Locked;
        next.locked_by = Some(actor);
        next.locked_at = Some(now);
        next.updated_at = now;
        Ok(next)
    }

    pub fn reopen(
        &self,
        actor: UserId,
        reason: String,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if self.status != MonthEndClosingStatus::Locked {
            return Err(DomainError::conflict("只有已锁定的月结单可以反结账"));
        }
        let reason = validate_reason(&reason)?;
        let mut next = self.clone();
        next.status = MonthEndClosingStatus::Reopened;
        next.reopened_by = Some(actor);
        next.reopened_at = Some(now);
        next.reason = Some(reason);
        next.updated_at = now;
        Ok(next)
    }

    /// 反结账时恢复月结前结存单价所需的成本调整目标价。
    pub fn pre_close_average_cost(&self) -> Result<Price6, DomainError> {
        if self.ending_quantity.raw() <= 0 {
            return Err(DomainError::validation("无结存数量，无需恢复月结前单价"));
        }
        Price6::from_amount_and_qty(self.ending_amount_before, self.ending_quantity)
    }
}

/// 校验并返回规范化的 `YYYY-MM` 期间。
pub fn validate_period(period: &str) -> Result<&str, DomainError> {
    let value = period.trim();
    let invalid = || DomainError::validation("会计期间格式必须为 YYYY-MM");
    if value.len() != 7 {
        return Err(invalid());
    }
    let month = value
        .get(5..7)
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    let valid = value.as_bytes()[..4].iter().all(u8::is_ascii_digit)
        && value.as_bytes()[4] == b'-'
        && (1..=12).contains(&month);
    if valid { Ok(value) } else { Err(invalid()) }
}

/// 返回期间的左闭右开日期范围，供 SQLite/PG 仓储共用。
pub fn period_date_bounds(period: &str) -> Result<(NaiveDate, NaiveDate), DomainError> {
    let period = validate_period(period)?;
    let year: i32 = period[..4]
        .parse()
        .map_err(|_| DomainError::validation("会计期间格式必须为 YYYY-MM"))?;
    let month: u32 = period[5..7]
        .parse()
        .map_err(|_| DomainError::validation("会计期间格式必须为 YYYY-MM"))?;
    let start = NaiveDate::from_ymd_opt(year, month, 1)
        .ok_or_else(|| DomainError::validation("会计期间日期无效"))?;
    let end = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .ok_or_else(|| DomainError::validation("会计期间日期无效"))?;
    Ok((start, end))
}

fn validate_reason(reason: &str) -> Result<String, DomainError> {
    let reason = reason.trim().to_string();
    if reason.is_empty() {
        return Err(DomainError::validation("反结账原因不能为空"));
    }
    if reason.chars().count() > 500 {
        return Err(DomainError::validation("反结账原因不能超过 500 个字符"));
    }
    Ok(reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn qty(value: &str) -> Qty4 {
        value.parse().unwrap()
    }

    fn money(value: &str) -> Money4 {
        value.parse().unwrap()
    }

    fn flow(id: u8, quantity: Qty4, amount: Money4) -> MonthlyIssueInput {
        MonthlyIssueInput {
            cost_flow_id: StockCostFlowId::from_uuid(Uuid::from_u128(u128::from(id))),
            quantity,
            provisional_amount: amount,
        }
    }

    #[test]
    fn full_month_average_revalues_issues_and_keeps_original_amounts() {
        let result = MonthlyAverageCosting::close(MonthlyAverageInput {
            opening_quantity: qty("10"),
            opening_amount: money("100"),
            receipt_quantity: qty("10"),
            receipt_amount: money("300"),
            period_adjustment_amount: Money4::ZERO,
            issues: vec![
                flow(1, qty("4"), money("40")),
                flow(2, qty("6"), money("60")),
            ],
        })
        .unwrap();

        assert_eq!(result.final_average_cost, "20.000000".parse().unwrap());
        assert_eq!(result.final_issue_amount, money("200"));
        assert_eq!(result.provisional_issue_amount, money("100"));
        assert_eq!(result.issue_quantity, qty("10"));
        assert_eq!(result.ending_quantity, qty("10"));
        assert_eq!(result.ending_amount_before, money("300"));
        assert_eq!(result.ending_amount_after, money("200"));
        assert_eq!(result.inventory_adjustment_amount, money("-100"));
        assert_eq!(result.lines.len(), 2);
        assert_eq!(result.lines[0].adjustment_amount, money("40"));
        assert_eq!(result.lines[1].adjustment_amount, money("60"));
    }

    #[test]
    fn final_issue_absorbs_rounding_tail() {
        let result = MonthlyAverageCosting::close(MonthlyAverageInput {
            opening_quantity: qty("3"),
            opening_amount: money("10"),
            receipt_quantity: Qty4::ZERO,
            receipt_amount: Money4::ZERO,
            period_adjustment_amount: Money4::ZERO,
            issues: vec![
                flow(1, qty("1"), money("3.3333")),
                flow(2, qty("2"), money("6.6666")),
            ],
        })
        .unwrap();

        assert_eq!(result.final_issue_amount, money("10"));
        assert_eq!(result.ending_amount_after, Money4::ZERO);
    }

    #[test]
    fn closing_rejects_excess_issue_and_invalid_period() {
        assert!(
            MonthlyAverageCosting::close(MonthlyAverageInput {
                opening_quantity: qty("1"),
                opening_amount: money("10"),
                receipt_quantity: Qty4::ZERO,
                receipt_amount: Money4::ZERO,
                period_adjustment_amount: Money4::ZERO,
                issues: vec![flow(1, qty("2"), money("10"))],
            })
            .is_err()
        );
        assert!(validate_period("2026-13").is_err());
        assert_eq!(validate_period("2026-12"), Ok("2026-12"));
        assert_eq!(
            period_date_bounds("2026-12").unwrap(),
            (
                NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()
            )
        );
    }

    #[test]
    fn status_transitions_are_sequential_and_reopen_requires_reason() {
        let closing = MonthEndClosing::new(
            TenantId::new(),
            "2026-12".into(),
            WarehouseId::new(),
            SkuId::new(),
            &MonthlyAverageInput {
                opening_quantity: qty("1"),
                opening_amount: money("10"),
                receipt_quantity: Qty4::ZERO,
                receipt_amount: Money4::ZERO,
                period_adjustment_amount: Money4::ZERO,
                issues: vec![],
            },
            MonthlyAverageCosting::close(MonthlyAverageInput {
                opening_quantity: qty("1"),
                opening_amount: money("10"),
                receipt_quantity: Qty4::ZERO,
                receipt_amount: Money4::ZERO,
                period_adjustment_amount: Money4::ZERO,
                issues: vec![],
            })
            .unwrap(),
            UserId::new(),
            Utc::now(),
        )
        .unwrap();
        let actor = UserId::new();
        assert!(closing.lock(actor, Utc::now()).is_err());
        let reviewed = closing.review(actor, Utc::now()).unwrap();
        let locked = reviewed.lock(actor, Utc::now()).unwrap();
        assert!(locked.reopen(actor, "  ".into(), Utc::now()).is_err());
        let reopened = locked
            .reopen(actor, "反结账重算".into(), Utc::now())
            .unwrap();
        assert_eq!(reopened.status, MonthEndClosingStatus::Reopened);
        assert!(reopened.review(actor, Utc::now()).is_err());
    }
}
