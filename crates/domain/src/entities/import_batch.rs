use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    DomainError, ImportBatchId, ImportSourceDocumentId, ImportStagingId, PartnerId, Rate6, SkuId,
    TenantId, UserId, WarehouseId,
};

pub const AUTO_MATCH_MIN: i32 = 9000;
pub const MANUAL_MATCH_MIN: i32 = 7000;
pub const MIN_SCORE_GAP: i32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportBatchStatus {
    Pending,
    Matching,
    Importing,
    Verifying,
    Done,
    Failed,
    RolledBack,
}

impl ImportBatchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Matching => "matching",
            Self::Importing => "importing",
            Self::Verifying => "verifying",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::RolledBack => "rolled_back",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "pending" => Some(Self::Pending),
            "matching" => Some(Self::Matching),
            "importing" => Some(Self::Importing),
            "verifying" => Some(Self::Verifying),
            "done" => Some(Self::Done),
            "failed" => Some(Self::Failed),
            "rolled_back" => Some(Self::RolledBack),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportRowStatus {
    Pending,
    Matched,
    Conflict,
    Imported,
    Error,
    RolledBack,
}

impl ImportRowStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Matched => "matched",
            Self::Conflict => "conflict",
            Self::Imported => "imported",
            Self::Error => "error",
            Self::RolledBack => "rolled_back",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "pending" => Some(Self::Pending),
            "matched" => Some(Self::Matched),
            "conflict" => Some(Self::Conflict),
            "imported" => Some(Self::Imported),
            "error" => Some(Self::Error),
            "rolled_back" => Some(Self::RolledBack),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportScope {
    MasterData,
    Opening,
    HistoryArchive,
    RunningBills,
}

impl ImportScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MasterData => "master_data",
            Self::Opening => "opening",
            Self::HistoryArchive => "history_archive",
            Self::RunningBills => "running_bills",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value.trim() {
            "master_data" => Ok(Self::MasterData),
            "opening" => Ok(Self::Opening),
            "history_archive" => Ok(Self::HistoryArchive),
            "running_bills" => Ok(Self::RunningBills),
            _ => Err(DomainError::validation(
                "导入范围必须为 master_data、opening、history_archive 或 running_bills",
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportBatch {
    pub id: ImportBatchId,
    pub tenant_id: TenantId,
    pub source_system: String,
    pub scope: ImportScope,
    pub status: ImportBatchStatus,
    pub total_rows: i32,
    pub matched_rows: i32,
    pub conflict_rows: i32,
    pub created_by: Option<UserId>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl ImportBatch {
    pub fn new(
        tenant_id: TenantId,
        source_system: String,
        scope: &str,
        created_by: UserId,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let source_system = source_system.trim().to_string();
        if source_system.is_empty() || source_system.chars().count() > 64 {
            return Err(DomainError::validation("来源系统必须为 1–64 个字符"));
        }
        Ok(Self {
            id: ImportBatchId::new(),
            tenant_id,
            source_system,
            scope: ImportScope::parse(scope)?,
            status: ImportBatchStatus::Pending,
            total_rows: 0,
            matched_rows: 0,
            conflict_rows: 0,
            created_by: Some(created_by),
            created_at: now,
            finished_at: None,
        })
    }

    pub fn transition(
        &self,
        next: ImportBatchStatus,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let allowed = matches!(
            (self.status, next),
            (
                ImportBatchStatus::Pending,
                ImportBatchStatus::Matching | ImportBatchStatus::Failed
            ) | (
                ImportBatchStatus::Matching,
                ImportBatchStatus::Importing
                    | ImportBatchStatus::Verifying
                    | ImportBatchStatus::Failed
            ) | (
                ImportBatchStatus::Importing,
                ImportBatchStatus::Verifying | ImportBatchStatus::Failed
            ) | (
                ImportBatchStatus::Verifying,
                ImportBatchStatus::Done | ImportBatchStatus::Failed
            ) | (ImportBatchStatus::Failed, ImportBatchStatus::Pending)
                | (
                    ImportBatchStatus::Pending
                        | ImportBatchStatus::Matching
                        | ImportBatchStatus::Importing
                        | ImportBatchStatus::Verifying
                        | ImportBatchStatus::Failed,
                    ImportBatchStatus::RolledBack
                )
        );
        if !allowed {
            return Err(DomainError::conflict(format!(
                "导入批次不能从 {} 切换到 {}",
                self.status.as_str(),
                next.as_str()
            )));
        }
        let mut batch = self.clone();
        batch.status = next;
        batch.finished_at = matches!(
            next,
            ImportBatchStatus::Done | ImportBatchStatus::Failed | ImportBatchStatus::RolledBack
        )
        .then_some(now);
        Ok(batch)
    }

    pub fn with_counts(
        &self,
        total_rows: i32,
        matched_rows: i32,
        conflict_rows: i32,
    ) -> Result<Self, DomainError> {
        if total_rows < 0 || matched_rows < 0 || conflict_rows < 0 || matched_rows > total_rows {
            return Err(DomainError::validation("导入批次统计数不合法"));
        }
        let mut batch = self.clone();
        batch.total_rows = total_rows;
        batch.matched_rows = matched_rows;
        batch.conflict_rows = conflict_rows;
        Ok(batch)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportStagingRow {
    pub id: ImportStagingId,
    pub tenant_id: TenantId,
    pub batch_id: ImportBatchId,
    pub row_no: i32,
    pub raw_json: Value,
    pub row_status: ImportRowStatus,
    pub target_sku_id: Option<SkuId>,
    pub target_partner_id: Option<PartnerId>,
    pub target_warehouse_id: Option<WarehouseId>,
    pub match_score: Option<i32>,
    pub error_message: Option<String>,
}

impl ImportStagingRow {
    pub fn new(
        tenant_id: TenantId,
        batch_id: ImportBatchId,
        row_no: i32,
        raw_json: Value,
    ) -> Result<Self, DomainError> {
        if row_no <= 0 {
            return Err(DomainError::validation("导入行号必须从 1 开始"));
        }
        if !raw_json.is_object() {
            return Err(DomainError::validation("导入原始行必须是 JSON 对象"));
        }
        Ok(Self {
            id: ImportStagingId::new(),
            tenant_id,
            batch_id,
            row_no,
            raw_json,
            row_status: ImportRowStatus::Pending,
            target_sku_id: None,
            target_partner_id: None,
            target_warehouse_id: None,
            match_score: None,
            error_message: None,
        })
    }

    pub fn decide(
        &self,
        status: ImportRowStatus,
        sku: Option<SkuId>,
        partner: Option<PartnerId>,
        warehouse: Option<WarehouseId>,
        score: Option<i32>,
        error: Option<String>,
    ) -> Result<Self, DomainError> {
        if let Some(score) = score
            && !(0..=10_000).contains(&score)
        {
            return Err(DomainError::validation("匹配分必须在 0–1 之间"));
        }
        let mut row = self.clone();
        row.row_status = status;
        row.target_sku_id = sku;
        row.target_partner_id = partner;
        row.target_warehouse_id = warehouse;
        row.match_score = score;
        row.error_message = error;
        Ok(row)
    }
}

pub struct ImportMatcher;

impl ImportMatcher {
    pub fn normalize(value: &str) -> String {
        let mut out = String::new();
        for ch in value.trim().chars() {
            let normalized = match ch {
                '\u{3000}' => ' ',
                '\u{FF01}'..='\u{FF5E}' => char::from_u32(ch as u32 - 0xFEE0).unwrap_or(ch),
                c if c.is_control() => continue,
                c => c,
            };
            if normalized.is_alphanumeric() || normalized == ' ' {
                out.push(normalized.to_lowercase().next().unwrap_or(normalized));
            } else {
                out.push(' ');
            }
        }
        let mut collapsed = String::new();
        let mut pending_space = false;
        for token in out.split_whitespace() {
            let token = match token {
                "公斤" | "千克" | "kg" => "kg",
                "袋" | "包" => "bag",
                "箱" | "件" => "box",
                other => other,
            };
            if pending_space && !collapsed.is_empty() {
                collapsed.push(' ');
            }
            collapsed.push_str(token);
            pending_space = true;
        }
        collapsed
    }

    /// Weighted score in ten-thousandths, matching the design document formula.
    pub fn score(
        source_name: &str,
        source_spec: Option<&str>,
        source_unit: &str,
        candidate: &ImportMatchCandidate,
    ) -> i32 {
        let name = Self::similarity(
            &Self::normalize(source_name),
            &Self::normalize(&candidate.name),
        );
        let spec = match source_spec.filter(|value| !value.trim().is_empty()) {
            Some(value) => {
                Self::similarity(&Self::normalize(value), &Self::normalize(&candidate.spec))
            }
            None => {
                if candidate.spec.trim().is_empty() {
                    10_000
                } else {
                    0
                }
            }
        };
        let unit = if Self::normalize(source_unit) == Self::normalize(&candidate.unit_name)
            || candidate
                .conversion_factor
                .is_some_and(|factor| factor > Rate6::ZERO)
        {
            10_000
        } else {
            0
        };
        // 品牌与分类是弱提示：源行或候选没有品牌信息时视为中性，避免把缺失
        // 当成不匹配，使名称/规格/单位完全一致的候选永远达不到自动绑定阈值。
        let brand = match candidate.brand.as_deref() {
            Some(brand) if !brand.is_empty() => {
                if source_name.contains(brand) {
                    10_000
                } else {
                    0
                }
            }
            _ => 10_000,
        };
        let category = if candidate.category_matches {
            10_000
        } else {
            0
        };
        ((4_500 * name + 2_500 * spec + 1_500 * unit + 1_000 * brand + 500 * category) / 10_000)
            .clamp(0, 10_000)
    }

    fn similarity(left: &str, right: &str) -> i32 {
        if left == right {
            return 10_000;
        }
        if left.is_empty() || right.is_empty() {
            return 0;
        }
        let left_chars: Vec<char> = left.chars().collect();
        let right_chars: Vec<char> = right.chars().collect();
        let left_bigrams: Vec<(char, char)> = left_chars.windows(2).map(|w| (w[0], w[1])).collect();
        let right_bigrams: Vec<(char, char)> =
            right_chars.windows(2).map(|w| (w[0], w[1])).collect();
        let overlap = left_bigrams
            .iter()
            .filter(|bigram| right_bigrams.contains(bigram))
            .count();
        let total = left_bigrams.len() + right_bigrams.len();
        if total == 0 {
            0
        } else {
            (20_000 * overlap / total) as i32
        }
    }

    pub fn decide(candidates: Vec<ImportMatchCandidate>) -> ImportMatchDecision {
        let mut candidates = candidates;
        candidates.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.target_id.cmp(&right.target_id))
        });
        let Some(best) = candidates.first().cloned() else {
            return ImportMatchDecision::CreateNew;
        };
        let gap = candidates
            .get(1)
            .map(|second| best.score - second.score)
            .unwrap_or(10_000);
        if best.score >= 9_000 && gap >= 1_000 {
            return ImportMatchDecision::AutoBind(best);
        }
        if best.score >= 7_000 {
            return ImportMatchDecision::Manual(candidates.into_iter().take(3).collect());
        }
        ImportMatchDecision::CreateNew
    }

    pub fn ensure_unit_convertible(
        source_unit: &str,
        target_unit: &str,
        factor: Option<Rate6>,
    ) -> Result<Rate6, DomainError> {
        if Self::normalize(source_unit) == Self::normalize(target_unit) {
            return Ok(Rate6::from_raw(1_000_000));
        }
        match factor {
            Some(factor) if factor > Rate6::ZERO => Ok(factor),
            _ => Err(DomainError::validation(
                "来源单位与目标单位不同且没有可用换算关系，禁止导入该行",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportSourceDocumentStatus {
    Staged,
    Imported,
    Conflict,
    Reversed,
}

impl ImportSourceDocumentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Staged => "staged",
            Self::Imported => "imported",
            Self::Conflict => "conflict",
            Self::Reversed => "reversed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "staged" => Some(Self::Staged),
            "imported" => Some(Self::Imported),
            "conflict" => Some(Self::Conflict),
            "reversed" => Some(Self::Reversed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportSourceDocument {
    pub id: ImportSourceDocumentId,
    pub tenant_id: TenantId,
    pub source_system: String,
    pub source_doc_no: String,
    pub batch_id: ImportBatchId,
    pub status: ImportSourceDocumentStatus,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ImportDocumentReservation {
    Created(ImportSourceDocument),
    Replayed(ImportSourceDocument),
    ImportedConflict(ImportSourceDocument),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportMatchCandidate {
    pub target_id: uuid::Uuid,
    pub name: String,
    pub spec: String,
    pub unit_name: String,
    pub brand: Option<String>,
    pub category_matches: bool,
    pub conversion_factor: Option<Rate6>,
    pub score: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ImportMatchDecision {
    AutoBind(ImportMatchCandidate),
    Manual(Vec<ImportMatchCandidate>),
    CreateNew,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: u8, name: &str, score: i32) -> ImportMatchCandidate {
        ImportMatchCandidate {
            target_id: uuid::Uuid::from_u128(id as u128),
            name: name.into(),
            spec: String::new(),
            unit_name: "kg".into(),
            brand: None,
            category_matches: false,
            conversion_factor: Some(Rate6::from_raw(1_000_000)),
            score,
        }
    }

    #[test]
    fn confirmed_mapping_and_close_scores_require_manual_decision() {
        let candidates = vec![
            candidate(1, "土鸡蛋 30枚", 9_200),
            candidate(2, "土鸡蛋 30 枚装", 9_100),
        ];
        assert!(matches!(
            ImportMatcher::decide(candidates),
            ImportMatchDecision::Manual(_)
        ));
        let single = vec![candidate(3, "土鸡蛋", 9_500)];
        assert!(matches!(
            ImportMatcher::decide(single),
            ImportMatchDecision::AutoBind(_)
        ));
    }

    #[test]
    fn exact_core_match_auto_binds_when_brand_is_absent() {
        let candidate = ImportMatchCandidate {
            target_id: uuid::Uuid::from_u128(4),
            name: "土鸡蛋".into(),
            spec: "SKU-EGG-30".into(),
            unit_name: "kg".into(),
            brand: None,
            category_matches: false,
            conversion_factor: Some(Rate6::from_raw(1_000_000)),
            score: 0,
        };
        let score = ImportMatcher::score("土鸡蛋", Some("SKU-EGG-30"), "kg", &candidate);
        assert_eq!(score, 9_500);
        assert!(matches!(
            ImportMatcher::decide(vec![ImportMatchCandidate { score, ..candidate }]),
            ImportMatchDecision::AutoBind(_)
        ));
    }

    #[test]
    fn matched_batch_can_move_directly_to_verifying() {
        let batch = ImportBatch {
            id: ImportBatchId::new(),
            tenant_id: TenantId::new(),
            source_system: "erp".into(),
            scope: ImportScope::MasterData,
            status: ImportBatchStatus::Matching,
            total_rows: 1,
            matched_rows: 1,
            conflict_rows: 0,
            created_by: None,
            created_at: Utc::now(),
            finished_at: None,
        };
        let verified = batch
            .transition(ImportBatchStatus::Verifying, Utc::now())
            .unwrap();
        assert_eq!(verified.status, ImportBatchStatus::Verifying);
    }

    #[test]
    fn normalization_folds_width_synonyms_and_spaces() {
        assert_eq!(
            ImportMatcher::normalize("土鸡蛋（30枚）　公斤"),
            "土鸡蛋 30枚 kg"
        );
    }

    #[test]
    fn unit_without_conversion_is_blocked() {
        assert!(ImportMatcher::ensure_unit_convertible("箱", "袋", None).is_err());
        assert!(
            ImportMatcher::ensure_unit_convertible("箱", "袋", Some(Rate6::from_raw(2_000_000)),)
                .is_ok()
        );
    }
}
