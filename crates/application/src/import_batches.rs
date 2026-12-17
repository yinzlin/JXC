use std::sync::Arc;

use chrono::Utc;
use jxc_contracts::{
    AppendImportRowsRequest, ConfirmImportMatchRequest, CreateImportBatchRequest, ImportBatchDto,
    ImportBatchListQuery, ImportBatchReportDto, ImportCandidateDto, ImportConflictDto,
    ImportStagingRowDto, Page as ContractPage, RollbackImportBatchRequest,
};
use jxc_domain::*;
use rust_decimal::{Decimal, prelude::FromStr};
use serde_json::Value;

use crate::{
    AccountingPeriodRepository, AccountingPeriodStatus, ActorContext, AppError, require_admin,
};

pub struct ImportBatchService {
    imports: Arc<dyn ImportRepository>,
    mappings: Arc<dyn ExternalMappingRepository>,
    periods: Arc<dyn AccountingPeriodRepository>,
    audit_logs: Arc<dyn AuditLogRepository>,
}

impl ImportBatchService {
    pub fn new(
        imports: Arc<dyn ImportRepository>,
        mappings: Arc<dyn ExternalMappingRepository>,
        periods: Arc<dyn AccountingPeriodRepository>,
        audit_logs: Arc<dyn AuditLogRepository>,
    ) -> Self {
        Self {
            imports,
            mappings,
            periods,
            audit_logs,
        }
    }

    pub async fn create(
        &self,
        actor: ActorContext,
        request: CreateImportBatchRequest,
    ) -> Result<ImportBatchDto, AppError> {
        require_admin(actor.role)?;
        let batch = ImportBatch::new(
            actor.tenant_id,
            request.source_system,
            &request.scope,
            actor.user_id,
            Utc::now(),
        )?;
        self.imports.create_batch(&batch).await?;
        self.append_audit(&actor, &batch, "create", serde_json::json!({}))
            .await?;
        Ok(to_batch_dto(&batch))
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        query: ImportBatchListQuery,
    ) -> Result<ContractPage<ImportBatchDto>, AppError> {
        let status = match query.status.as_deref() {
            Some(raw) => Some(
                ImportBatchStatus::parse(raw)
                    .ok_or_else(|| AppError::validation("导入批次状态无效"))?,
            ),
            None => None,
        };
        let limit = query.limit.unwrap_or(50).clamp(1, 200);
        let offset = query.offset.unwrap_or(0).max(0);
        let page = self
            .imports
            .list_batches(
                actor.tenant_id,
                ImportBatchFilter {
                    status,
                    limit,
                    offset,
                },
            )
            .await?;
        Ok(ContractPage::new(
            page.items.iter().map(to_batch_dto).collect(),
            page.total,
            limit,
            offset,
        ))
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        id: ImportBatchId,
    ) -> Result<ImportBatchDto, AppError> {
        Ok(to_batch_dto(&self.load(actor.tenant_id, id).await?))
    }

    pub async fn append_rows(
        &self,
        actor: ActorContext,
        id: ImportBatchId,
        request: AppendImportRowsRequest,
    ) -> Result<ImportBatchDto, AppError> {
        require_admin(actor.role)?;
        let batch = self.load(actor.tenant_id, id).await?;
        if batch.status != ImportBatchStatus::Pending {
            return Err(AppError::conflict("只有待处理批次可以追加原始行"));
        }
        if request.rows.is_empty() || request.rows.len() > 1000 {
            return Err(AppError::validation("每次必须导入 1–1000 行"));
        }
        let existing = self.imports.list_rows(actor.tenant_id, id, None).await?;
        self.reject_closed_periods(actor.tenant_id, &request.rows)
            .await?;

        let mut rows = Vec::with_capacity(request.rows.len());
        let mut errors = 0_i32;
        for (index, raw) in request.rows.into_iter().enumerate() {
            let row_no = existing.len() as i32 + index as i32 + 1;
            let mut row = match ImportStagingRow::new(actor.tenant_id, id, row_no, raw) {
                Ok(row) => row,
                Err(error) => return Err(AppError::from(error)),
            };
            if let Some(doc_no) = string_field(
                row.raw_json.as_object().unwrap(),
                &["source_doc_no", "doc_no", "bill_no"],
            ) {
                match self
                    .imports
                    .reserve_source_document(actor.tenant_id, id, &batch.source_system, &doc_no)
                    .await?
                {
                    ImportDocumentReservation::ImportedConflict(_) => {
                        row = row.decide(
                            ImportRowStatus::Error,
                            None,
                            None,
                            None,
                            None,
                            Some(format!("来源单据 {doc_no} 已记账，不能覆盖")),
                        )?;
                        errors += 1;
                    }
                    ImportDocumentReservation::Replayed(_) => {
                        row = row.decide(
                            ImportRowStatus::Error,
                            None,
                            None,
                            None,
                            None,
                            Some(format!("来源单据 {doc_no} 已在其他批次暂存")),
                        )?;
                        errors += 1;
                    }
                    ImportDocumentReservation::Created(_) => {}
                }
            }
            rows.push(row);
        }
        self.imports.append_rows(&rows).await?;
        let total = existing.len() as i32 + rows.len() as i32;
        let updated = batch.with_counts(total, batch.matched_rows, errors)?;
        self.imports.update_batch(&updated).await?;
        self.append_audit(
            &actor,
            &updated,
            "append_rows",
            serde_json::json!({ "rows": rows.len(), "errors": errors }),
        )
        .await?;
        Ok(to_batch_dto(&updated))
    }

    pub async fn list_rows(
        &self,
        actor: ActorContext,
        id: ImportBatchId,
        status: Option<ImportRowStatus>,
    ) -> Result<Vec<ImportStagingRowDto>, AppError> {
        self.load(actor.tenant_id, id).await?;
        Ok(self
            .imports
            .list_rows(actor.tenant_id, id, status)
            .await?
            .iter()
            .map(to_row_dto)
            .collect())
    }

    pub async fn conflicts(
        &self,
        actor: ActorContext,
        id: ImportBatchId,
    ) -> Result<Vec<ImportConflictDto>, AppError> {
        let batch = self.load(actor.tenant_id, id).await?;
        let rows = self
            .imports
            .list_rows(actor.tenant_id, id, Some(ImportRowStatus::Conflict))
            .await?;
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let candidates = self
                .candidates_for_row(actor.tenant_id, &batch, &row)
                .await?;
            result.push(ImportConflictDto {
                row: to_row_dto(&row),
                candidates: candidates
                    .into_iter()
                    .map(|candidate| to_candidate_dto(&candidate))
                    .collect(),
                reason: row.error_message.clone().unwrap_or_default(),
            });
        }
        Ok(result)
    }

    pub async fn run_matching(
        &self,
        actor: ActorContext,
        id: ImportBatchId,
    ) -> Result<ImportBatchDto, AppError> {
        require_admin(actor.role)?;
        let batch = self.load(actor.tenant_id, id).await?;
        if !matches!(
            batch.status,
            ImportBatchStatus::Pending | ImportBatchStatus::Matching | ImportBatchStatus::Failed
        ) {
            return Err(AppError::conflict("当前批次状态不能执行匹配"));
        }
        let now = Utc::now();
        let matching = if batch.status != ImportBatchStatus::Matching {
            let next = batch.transition(ImportBatchStatus::Matching, now)?;
            self.imports.update_batch(&next).await?;
            next
        } else {
            batch.clone()
        };
        let rows = self
            .imports
            .list_rows(actor.tenant_id, id, Some(ImportRowStatus::Pending))
            .await?;
        let mut matched = batch.matched_rows;
        let mut conflicts = batch.conflict_rows;

        for row in rows {
            let decision = self.decide_row(actor.tenant_id, &matching, &row).await?;
            let updated = row.decide(
                decision.status,
                decision.sku,
                decision.partner,
                decision.warehouse,
                decision.score,
                decision.error,
            )?;
            self.imports.update_row(&updated).await?;
            match updated.row_status {
                ImportRowStatus::Matched => matched += 1,
                ImportRowStatus::Conflict | ImportRowStatus::Error => conflicts += 1,
                _ => {}
            }
        }

        let counted = matching.with_counts(matching.total_rows, matched, conflicts)?;
        let verifying = counted.transition(ImportBatchStatus::Verifying, Utc::now())?;
        self.imports.update_batch(&verifying).await?;
        self.append_audit(
            &actor,
            &verifying,
            "match",
            serde_json::json!({ "matched": matched, "conflicts": conflicts }),
        )
        .await?;
        Ok(to_batch_dto(&verifying))
    }

    pub async fn confirm(
        &self,
        actor: ActorContext,
        id: ImportBatchId,
        row_id: ImportStagingId,
        request: ConfirmImportMatchRequest,
    ) -> Result<ImportStagingRowDto, AppError> {
        require_admin(actor.role)?;
        if request.reason.trim().is_empty() {
            return Err(AppError::validation("人工确认必须填写原因"));
        }
        let batch = self.load(actor.tenant_id, id).await?;
        let row = self
            .imports
            .list_rows(actor.tenant_id, id, None)
            .await?
            .into_iter()
            .find(|row| row.id == row_id)
            .ok_or_else(|| AppError::not_found("导入行不存在"))?;
        if row.row_status != ImportRowStatus::Conflict {
            return Err(AppError::conflict("只有冲突行可以人工确认"));
        }
        let entity_type = ExternalEntityType::parse(&request.entity_type)?;
        let target_id = request
            .target_id
            .trim()
            .parse::<uuid::Uuid>()
            .map_err(|_| AppError::validation("目标对象 ID 无效"))?;
        if !self
            .imports
            .validate_target(actor.tenant_id, entity_type, target_id)
            .await?
        {
            return Err(AppError::validation("目标对象不存在或不属于当前租户"));
        }
        let source_code =
            source_code(&row.raw_json).ok_or_else(|| AppError::validation("导入行缺少来源编码"))?;
        let mut mapping = ExternalMapping::new(
            actor.tenant_id,
            entity_type,
            &batch.source_system,
            &source_code,
            target_id,
            MappingMatchType::Manual,
            10_000,
        )?;
        mapping.batch_id = Some(batch.id.as_uuid());
        self.mappings
            .bind(
                &mapping,
                &format!("import-confirm-{}-{}", row.id, target_id),
            )
            .await?;
        let (sku, partner, warehouse) = target_of(
            entity_type,
            target_id,
            row.target_sku_id,
            row.target_partner_id,
            row.target_warehouse_id,
        );
        let updated = row.decide(
            ImportRowStatus::Matched,
            sku,
            partner,
            warehouse,
            Some(10_000),
            None,
        )?;
        self.imports.update_row(&updated).await?;
        let counted = batch.with_counts(
            batch.total_rows,
            batch.matched_rows + 1,
            (batch.conflict_rows - 1).max(0),
        )?;
        self.imports.update_batch(&counted).await?;
        self.append_audit(
            &actor,
            &counted,
            "confirm",
            serde_json::json!({
                "row_id": row.id.to_string(),
                "target_id": target_id,
                "reason": request.reason,
            }),
        )
        .await?;
        Ok(to_row_dto(&updated))
    }

    pub async fn verify(
        &self,
        actor: ActorContext,
        id: ImportBatchId,
    ) -> Result<ImportBatchReportDto, AppError> {
        require_admin(actor.role)?;
        let batch = self.load(actor.tenant_id, id).await?;
        let report = self.build_report(&batch, actor.tenant_id).await?;
        let status = if report.conflict_rows == 0
            && report.quantity_balanced
            && report.amount_balanced
            && report.document_count_balanced
        {
            ImportBatchStatus::Done
        } else {
            ImportBatchStatus::Failed
        };
        if batch.status != status {
            let next = batch.transition(status, Utc::now())?;
            self.imports.update_batch(&next).await?;
            self.append_audit(
                &actor,
                &next,
                "verify",
                serde_json::json!({ "status": next.status.as_str() }),
            )
            .await?;
            return Ok(self.build_report(&next, actor.tenant_id).await?);
        }
        Ok(report)
    }

    pub async fn report(
        &self,
        actor: ActorContext,
        id: ImportBatchId,
    ) -> Result<ImportBatchReportDto, AppError> {
        let batch = self.load(actor.tenant_id, id).await?;
        self.build_report(&batch, actor.tenant_id).await
    }

    pub async fn rollback(
        &self,
        actor: ActorContext,
        id: ImportBatchId,
        request: RollbackImportBatchRequest,
    ) -> Result<ImportBatchDto, AppError> {
        require_admin(actor.role)?;
        if request.reason.trim().is_empty() {
            return Err(AppError::validation("批次回滚必须填写原因"));
        }
        let batch = self.load(actor.tenant_id, id).await?;
        if batch.status == ImportBatchStatus::Done {
            return Err(AppError::conflict("已记账批次只能冲销，不能整批回滚"));
        }
        let rows = self.imports.list_rows(actor.tenant_id, id, None).await?;
        self.reject_closed_periods(
            actor.tenant_id,
            &rows
                .iter()
                .map(|row| row.raw_json.clone())
                .collect::<Vec<_>>(),
        )
        .await?;
        let changed = self
            .imports
            .rollback(
                actor.tenant_id,
                id,
                ImportSourceDocumentStatus::Reversed,
                Utc::now(),
            )
            .await?;
        if changed == 0 {
            return Err(AppError::conflict("批次已回滚或状态已变化"));
        }
        let rolled_back = batch.transition(ImportBatchStatus::RolledBack, Utc::now())?;
        self.append_audit(
            &actor,
            &rolled_back,
            "rollback",
            serde_json::json!({ "reason": request.reason }),
        )
        .await?;
        Ok(to_batch_dto(&rolled_back))
    }

    async fn load(&self, tenant_id: TenantId, id: ImportBatchId) -> Result<ImportBatch, AppError> {
        self.imports
            .get_batch(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::not_found("导入批次不存在"))
    }

    async fn candidates_for_row(
        &self,
        tenant_id: TenantId,
        batch: &ImportBatch,
        row: &ImportStagingRow,
    ) -> Result<Vec<ImportMatchCandidate>, AppError> {
        let mut candidates = self
            .imports
            .find_candidates(
                tenant_id,
                &ImportCandidateQuery {
                    entity_type: row_entity_type(row),
                    name: name(&row.raw_json).unwrap_or_default(),
                    spec: spec(&row.raw_json).unwrap_or_default(),
                    unit_name: unit(&row.raw_json).unwrap_or_default(),
                    category_hint: string_field(row.raw_json.as_object().unwrap(), &["category"]),
                    limit: 10,
                },
            )
            .await?;
        for candidate in &mut candidates {
            let factor = if !candidate.unit_name.trim().is_empty() {
                let id = SkuId::from(candidate.target_id);
                self.imports
                    .unit_factor(tenant_id, id, &unit(&row.raw_json).unwrap_or_default())
                    .await?
            } else {
                None
            };
            candidate.conversion_factor = factor;
            candidate.score = ImportMatcher::score(
                &name(&row.raw_json).unwrap_or_default(),
                spec(&row.raw_json).as_deref(),
                &unit(&row.raw_json).unwrap_or_default(),
                candidate,
            );
        }
        let _ = batch;
        Ok(candidates)
    }

    async fn decide_row(
        &self,
        tenant_id: TenantId,
        batch: &ImportBatch,
        row: &ImportStagingRow,
    ) -> Result<RowDecision, AppError> {
        let entity_type = row_entity_type(row);
        let Some(code) = source_code(&row.raw_json) else {
            return Ok(RowDecision::conflict("导入行缺少来源编码"));
        };
        if let Some(mapping) = self
            .mappings
            .find_by_source(tenant_id, entity_type, &batch.source_system, &code)
            .await?
        {
            if !self
                .imports
                .validate_target(tenant_id, entity_type, mapping.target_id)
                .await?
            {
                return Ok(RowDecision::conflict("已确认映射指向的目标对象不存在"));
            }
            return Ok(RowDecision::matched(
                entity_type,
                mapping.target_id,
                mapping.confidence_raw,
            ));
        }
        let candidates = self.candidates_for_row(tenant_id, batch, row).await?;
        let source_unit = unit(&row.raw_json).unwrap_or_default();
        let mut valid = Vec::new();
        for candidate in candidates {
            if entity_type == ExternalEntityType::Sku {
                if let Err(error) = ImportMatcher::ensure_unit_convertible(
                    &source_unit,
                    &candidate.unit_name,
                    candidate.conversion_factor,
                ) {
                    return Ok(RowDecision::conflict(error.to_string()));
                }
            }
            valid.push(candidate);
        }
        match ImportMatcher::decide(valid) {
            ImportMatchDecision::AutoBind(candidate) => {
                if !self
                    .imports
                    .validate_target(tenant_id, entity_type, candidate.target_id)
                    .await?
                {
                    return Ok(RowDecision::conflict("自动匹配的目标对象不存在"));
                }
                let mut mapping = ExternalMapping::new(
                    tenant_id,
                    entity_type,
                    &batch.source_system,
                    &code,
                    candidate.target_id,
                    MappingMatchType::Scored,
                    candidate.score,
                )?;
                mapping.batch_id = Some(batch.id.as_uuid());
                self.mappings
                    .bind(&mapping, &format!("import-match-{}", row.id))
                    .await?;
                Ok(RowDecision::matched(
                    entity_type,
                    candidate.target_id,
                    candidate.score,
                ))
            }
            ImportMatchDecision::Manual(candidates) => Ok(RowDecision::conflict(format!(
                "存在 {} 个候选，需人工确认",
                candidates.len()
            ))),
            ImportMatchDecision::CreateNew => {
                Ok(RowDecision::conflict("没有可用候选，请人工新建或选择目标"))
            }
        }
    }

    async fn build_report(
        &self,
        batch: &ImportBatch,
        tenant_id: TenantId,
    ) -> Result<ImportBatchReportDto, AppError> {
        let rows = self.imports.list_rows(tenant_id, batch.id, None).await?;
        let imported = rows
            .iter()
            .filter(|row| row.row_status == ImportRowStatus::Imported)
            .count() as i32;
        let mut notes = Vec::new();
        let mut quantity_balanced = true;
        let mut amount_balanced = true;
        for row in &rows {
            let object = row.raw_json.as_object().unwrap();
            let quantity = decimal_field(object, &["quantity", "qty"]);
            let unit_price = decimal_field(object, &["unit_price", "price"]);
            let amount = decimal_field(object, &["amount", "total_amount"]);
            match (quantity, unit_price, amount) {
                (Some(quantity), Some(unit_price), Some(amount)) => {
                    if quantity < Decimal::ZERO {
                        quantity_balanced = false;
                        notes.push(format!("第 {} 行数量为负", row.row_no));
                    }
                    if (amount - quantity * unit_price).abs() > Decimal::new(1, 2) {
                        amount_balanced = false;
                        notes.push(format!("第 {} 行金额与数量×单价不一致", row.row_no));
                    }
                }
                _ => {
                    notes.push(format!("第 {} 行缺少数量或金额字段", row.row_no));
                }
            }
        }
        let documents: Vec<String> = rows
            .iter()
            .filter_map(|row| source_doc(&row.raw_json))
            .collect();
        let document_count_balanced = documents.len() == {
            let mut unique = documents.clone();
            unique.sort();
            unique.dedup();
            unique.len()
        };
        if !document_count_balanced {
            notes.push("存在重复来源单据号".into());
        }
        let coverage = if batch.total_rows == 0 {
            Decimal::ZERO
        } else {
            Decimal::from(batch.matched_rows) / Decimal::from(batch.total_rows)
        };
        Ok(ImportBatchReportDto {
            batch: to_batch_dto(batch),
            total_rows: batch.total_rows,
            matched_rows: batch.matched_rows,
            conflict_rows: batch.conflict_rows,
            imported_rows: imported,
            sku_coverage: coverage.to_string(),
            quantity_balanced,
            amount_balanced,
            document_count_balanced,
            notes,
        })
    }

    async fn reject_closed_periods(
        &self,
        tenant_id: TenantId,
        rows: &[Value],
    ) -> Result<(), AppError> {
        for raw in rows {
            let Some(period) = period(raw) else { continue };
            let periods = self
                .periods
                .list(tenant_id, Some(&period), Some(&period))
                .await?;
            if periods
                .iter()
                .any(|row| row.status == AccountingPeriodStatus::Closed)
            {
                return Err(AppError::conflict(format!(
                    "会计期间 {period} 已结账，禁止导入或回滚该期数据"
                )));
            }
        }
        Ok(())
    }

    async fn append_audit(
        &self,
        actor: &ActorContext,
        batch: &ImportBatch,
        action: &str,
        detail: Value,
    ) -> Result<(), AppError> {
        self.audit_logs
            .append(
                AuditLogId::new(),
                Some(actor.tenant_id),
                Some(actor.user_id),
                &format!("import_batch.{action}"),
                "import_batch",
                Some(&batch.id.to_string()),
                detail,
            )
            .await?;
        Ok(())
    }
}

struct RowDecision {
    status: ImportRowStatus,
    sku: Option<SkuId>,
    partner: Option<PartnerId>,
    warehouse: Option<WarehouseId>,
    score: Option<i32>,
    error: Option<String>,
}

impl RowDecision {
    fn conflict(message: impl Into<String>) -> Self {
        Self {
            status: ImportRowStatus::Conflict,
            sku: None,
            partner: None,
            warehouse: None,
            score: None,
            error: Some(message.into()),
        }
    }

    fn matched(entity_type: ExternalEntityType, target: uuid::Uuid, score: i32) -> Self {
        let (sku, partner, warehouse) = target_of(entity_type, target, None, None, None);
        Self {
            status: ImportRowStatus::Matched,
            sku,
            partner,
            warehouse,
            score: Some(score),
            error: None,
        }
    }
}

fn target_of(
    entity_type: ExternalEntityType,
    target: uuid::Uuid,
    sku: Option<SkuId>,
    partner: Option<PartnerId>,
    warehouse: Option<WarehouseId>,
) -> (Option<SkuId>, Option<PartnerId>, Option<WarehouseId>) {
    match entity_type {
        ExternalEntityType::Sku => (Some(SkuId::from(target)), partner, warehouse),
        ExternalEntityType::Partner => (sku, Some(PartnerId::from(target)), warehouse),
        ExternalEntityType::Warehouse => (sku, partner, Some(WarehouseId::from(target))),
        ExternalEntityType::Goods => (sku, partner, warehouse),
    }
}

fn row_entity_type(row: &ImportStagingRow) -> ExternalEntityType {
    string_field(row.raw_json.as_object().unwrap(), &["entity_type"])
        .and_then(|value| ExternalEntityType::parse(&value).ok())
        .unwrap_or(ExternalEntityType::Sku)
}

fn string_field(object: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| object.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn source_code(raw: &Value) -> Option<String> {
    raw.as_object().and_then(|object| {
        string_field(
            object,
            &["source_code", "external_code", "sku_code", "code", "sku"],
        )
    })
}

fn source_doc(raw: &Value) -> Option<String> {
    raw.as_object()
        .and_then(|object| string_field(object, &["source_doc_no", "doc_no", "bill_no"]))
}

fn name(raw: &Value) -> Option<String> {
    raw.as_object()
        .and_then(|object| string_field(object, &["name", "product_name", "goods_name"]))
}

fn spec(raw: &Value) -> Option<String> {
    raw.as_object()
        .and_then(|object| string_field(object, &["spec", "specification"]))
}

fn unit(raw: &Value) -> Option<String> {
    raw.as_object()
        .and_then(|object| string_field(object, &["unit", "unit_name"]))
}

fn period(raw: &Value) -> Option<String> {
    let value = raw.as_object().and_then(|object| {
        string_field(object, &["period"]).or_else(|| {
            string_field(object, &["bill_date", "date"])
                .map(|date| date.chars().take(7).collect::<String>())
        })
    })?;
    (value.len() == 7 && value.as_bytes()[4] == b'-').then_some(value)
}

fn decimal_field(object: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<Decimal> {
    string_field(object, keys)
        .or_else(|| {
            keys.iter().find_map(|key| {
                object
                    .get(*key)
                    .and_then(Value::as_number)
                    .map(|n| n.to_string())
            })
        })
        .and_then(|value| Decimal::from_str(&value).ok())
}

fn to_batch_dto(batch: &ImportBatch) -> ImportBatchDto {
    ImportBatchDto {
        id: batch.id.to_string(),
        source_system: batch.source_system.clone(),
        scope: batch.scope.as_str().to_string(),
        status: batch.status.as_str().to_string(),
        total_rows: batch.total_rows,
        matched_rows: batch.matched_rows,
        conflict_rows: batch.conflict_rows,
        created_by: batch.created_by.map(|id| id.to_string()),
        created_at: batch.created_at.to_rfc3339(),
        finished_at: batch.finished_at.map(|at| at.to_rfc3339()),
    }
}

fn to_row_dto(row: &ImportStagingRow) -> ImportStagingRowDto {
    ImportStagingRowDto {
        id: row.id.to_string(),
        row_no: row.row_no,
        raw_json: row.raw_json.clone(),
        row_status: row.row_status.as_str().to_string(),
        target_sku_id: row.target_sku_id.map(|id| id.to_string()),
        target_partner_id: row.target_partner_id.map(|id| id.to_string()),
        target_warehouse_id: row.target_warehouse_id.map(|id| id.to_string()),
        match_score: row
            .match_score
            .map(|score| Decimal::new(score as i64, 4).to_string()),
        error_message: row.error_message.clone(),
    }
}

fn to_candidate_dto(candidate: &ImportMatchCandidate) -> ImportCandidateDto {
    ImportCandidateDto {
        target_id: candidate.target_id.to_string(),
        name: candidate.name.clone(),
        spec: candidate.spec.clone(),
        unit_name: candidate.unit_name.clone(),
        brand: candidate.brand.clone(),
        category_matches: candidate.category_matches,
        score: Decimal::new(candidate.score as i64, 4).to_string(),
    }
}
