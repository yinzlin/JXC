#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{AssertSqlSafe, Row, SqlitePool};

use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteImportRepository {
    pool: SqlitePool,
}

impl SqliteImportRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

const BATCH_COLUMNS: &str = "id,tenant_id,source_system,scope,status,total_rows,matched_rows, \
    conflict_rows,created_by,created_at,finished_at";

const ROW_COLUMNS: &str = "id,tenant_id,batch_id,row_no,raw_json,row_status,target_sku_id, \
    target_partner_id,target_warehouse_id,match_score,error_message";

fn map_batch(row: &sqlx::sqlite::SqliteRow) -> Result<ImportBatch, InfraError> {
    Ok(ImportBatch {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        source_system: support::text(row, "source_system")?,
        scope: ImportScope::parse(&support::text(row, "scope")?)?,
        status: parse_batch_status(row)?,
        total_rows: support::integer(row, "total_rows")? as i32,
        matched_rows: support::integer(row, "matched_rows")? as i32,
        conflict_rows: support::integer(row, "conflict_rows")? as i32,
        created_by: support::optional_uuid(row, "created_by")?.map(Into::into),
        created_at: support::datetime(row, "created_at")?,
        finished_at: support::optional_datetime(row, "finished_at")?,
    })
}

fn parse_batch_status(row: &sqlx::sqlite::SqliteRow) -> Result<ImportBatchStatus, InfraError> {
    ImportBatchStatus::parse(&support::text(row, "status")?)
        .ok_or_else(|| InfraError::message("无效导入批次状态"))
}

fn parse_row_status(row: &sqlx::sqlite::SqliteRow) -> Result<ImportRowStatus, InfraError> {
    ImportRowStatus::parse(&support::text(row, "row_status")?)
        .ok_or_else(|| InfraError::message("无效导入行状态"))
}

fn map_staging_row(row: &sqlx::sqlite::SqliteRow) -> Result<ImportStagingRow, InfraError> {
    let raw = support::text(row, "raw_json")?;
    let raw_json = serde_json::from_str(&raw)
        .map_err(|error| InfraError::message(format!("导入原始 JSON 无效: {error}")))?;
    let score: Option<i64> = row.try_get("match_score").map_err(InfraError::from)?;
    Ok(ImportStagingRow {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        batch_id: support::uuid(row, "batch_id")?.into(),
        row_no: support::integer(row, "row_no")? as i32,
        raw_json,
        row_status: parse_row_status(row)?,
        target_sku_id: support::optional_uuid(row, "target_sku_id")?.map(Into::into),
        target_partner_id: support::optional_uuid(row, "target_partner_id")?.map(Into::into),
        target_warehouse_id: support::optional_uuid(row, "target_warehouse_id")?.map(Into::into),
        match_score: score.map(|value| value as i32),
        error_message: support::optional_text(row, "error_message")?,
    })
}

fn map_document(row: &sqlx::sqlite::SqliteRow) -> Result<ImportSourceDocument, InfraError> {
    let status = ImportSourceDocumentStatus::parse(&support::text(row, "status")?)
        .ok_or_else(|| InfraError::message("无效来源单据状态"))?;
    Ok(ImportSourceDocument {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        source_system: support::text(row, "source_system")?,
        source_doc_no: support::text(row, "source_doc_no")?,
        batch_id: support::uuid(row, "batch_id")?.into(),
        status,
        created_at: support::datetime(row, "created_at")?,
    })
}

fn map_candidate(row: &sqlx::sqlite::SqliteRow) -> Result<ImportMatchCandidate, InfraError> {
    let brand: Option<String> = row.try_get("brand").map_err(InfraError::from)?;
    let category: i64 = row.try_get("category_matches").map_err(InfraError::from)?;
    Ok(ImportMatchCandidate {
        target_id: support::uuid(row, "target_id")?,
        name: support::text(row, "name")?,
        spec: support::optional_text(row, "spec")?.unwrap_or_default(),
        unit_name: support::optional_text(row, "unit_name")?.unwrap_or_default(),
        brand,
        category_matches: category != 0,
        conversion_factor: None,
        score: 0,
    })
}

#[async_trait]
impl ImportRepository for SqliteImportRepository {
    async fn create_batch(&self, batch: &ImportBatch) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO import_batch \
             (id,tenant_id,source_system,scope,status,total_rows,matched_rows,conflict_rows, \
              created_by,created_at,finished_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        )
        .bind(batch.id.to_string())
        .bind(batch.tenant_id.to_string())
        .bind(&batch.source_system)
        .bind(batch.scope.as_str())
        .bind(batch.status.as_str())
        .bind(batch.total_rows)
        .bind(batch.matched_rows)
        .bind(batch.conflict_rows)
        .bind(batch.created_by.map(|id| id.to_string()))
        .bind(support::timestamp(batch.created_at))
        .bind(batch.finished_at.map(support::timestamp))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn get_batch(
        &self,
        tenant_id: TenantId,
        id: ImportBatchId,
    ) -> Result<Option<ImportBatch>, DomainError> {
        let row = sqlx::query(AssertSqlSafe(format!(
            "SELECT {BATCH_COLUMNS} FROM import_batch WHERE tenant_id=?1 AND id=?2"
        )))
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.as_ref()
            .map(map_batch)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn list_batches(
        &self,
        tenant_id: TenantId,
        filter: ImportBatchFilter,
    ) -> Result<Page<ImportBatch>, DomainError> {
        let status = filter.status.map(|value| value.as_str().to_string());
        let where_sql = "tenant_id=?1 AND (?2 IS NULL OR status=?2)";
        let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM import_batch WHERE {where_sql}"
        )))
        .bind(tenant_id.to_string())
        .bind(&status)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT {BATCH_COLUMNS} FROM import_batch WHERE {where_sql} \
             ORDER BY created_at DESC, id DESC LIMIT ?3 OFFSET ?4"
        )))
        .bind(tenant_id.to_string())
        .bind(&status)
        .bind(filter.limit)
        .bind(filter.offset)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(Page {
            items: rows.iter().map(map_batch).collect::<Result<_, _>>()?,
            total,
        })
    }

    async fn update_batch(&self, batch: &ImportBatch) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE import_batch SET status=?3,total_rows=?4,matched_rows=?5, \
             conflict_rows=?6,finished_at=?7 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(batch.tenant_id.to_string())
        .bind(batch.id.to_string())
        .bind(batch.status.as_str())
        .bind(batch.total_rows)
        .bind(batch.matched_rows)
        .bind(batch.conflict_rows)
        .bind(batch.finished_at.map(support::timestamp))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn append_rows(&self, rows: &[ImportStagingRow]) -> Result<(), DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        for row in rows {
            sqlx::query(
                "INSERT INTO import_staging \
                 (id,tenant_id,batch_id,row_no,raw_json,row_status,target_sku_id, \
                  target_partner_id,target_warehouse_id,match_score,error_message) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            )
            .bind(row.id.to_string())
            .bind(row.tenant_id.to_string())
            .bind(row.batch_id.to_string())
            .bind(row.row_no)
            .bind(row.raw_json.to_string())
            .bind(row.row_status.as_str())
            .bind(row.target_sku_id.map(|id| id.to_string()))
            .bind(row.target_partner_id.map(|id| id.to_string()))
            .bind(row.target_warehouse_id.map(|id| id.to_string()))
            .bind(row.match_score)
            .bind(&row.error_message)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn list_rows(
        &self,
        tenant_id: TenantId,
        batch_id: ImportBatchId,
        status: Option<ImportRowStatus>,
    ) -> Result<Vec<ImportStagingRow>, DomainError> {
        let status = status.map(|value| value.as_str().to_string());
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT {ROW_COLUMNS} FROM import_staging \
             WHERE tenant_id=?1 AND batch_id=?2 AND (?3 IS NULL OR row_status=?3) \
             ORDER BY row_no"
        )))
        .bind(tenant_id.to_string())
        .bind(batch_id.to_string())
        .bind(&status)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.iter()
            .map(map_staging_row)
            .collect::<Result<_, _>>()
            .map_err(DomainError::from)
    }

    async fn update_row(&self, row: &ImportStagingRow) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE import_staging SET row_status=?4,target_sku_id=?5,target_partner_id=?6, \
             target_warehouse_id=?7,match_score=?8,error_message=?9 \
             WHERE tenant_id=?1 AND id=?2 AND batch_id=?3",
        )
        .bind(row.tenant_id.to_string())
        .bind(row.id.to_string())
        .bind(row.batch_id.to_string())
        .bind(row.row_status.as_str())
        .bind(row.target_sku_id.map(|id| id.to_string()))
        .bind(row.target_partner_id.map(|id| id.to_string()))
        .bind(row.target_warehouse_id.map(|id| id.to_string()))
        .bind(row.match_score)
        .bind(&row.error_message)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn reserve_source_document(
        &self,
        tenant_id: TenantId,
        batch_id: ImportBatchId,
        source_system: &str,
        source_doc_no: &str,
    ) -> Result<ImportDocumentReservation, DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let existing = sqlx::query(
            "SELECT id,tenant_id,source_system,source_doc_no,batch_id,status,created_at \
             FROM import_source_document \
             WHERE tenant_id=?1 AND source_system=?2 AND source_doc_no=?3",
        )
        .bind(tenant_id.to_string())
        .bind(source_system)
        .bind(source_doc_no)
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if let Some(row) = existing {
            let document = map_document(&row)?;
            if document.status == ImportSourceDocumentStatus::Imported {
                return Ok(ImportDocumentReservation::ImportedConflict(document));
            }
            if document.status == ImportSourceDocumentStatus::Reversed {
                sqlx::query(
                    "UPDATE import_source_document SET batch_id=?4,status='staged' \
                     WHERE tenant_id=?1 AND id=?2",
                )
                .bind(tenant_id.to_string())
                .bind(document.id.to_string())
                .bind(source_doc_no)
                .bind(batch_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(InfraError::from)?;
                let mut document = document;
                document.batch_id = batch_id;
                document.status = ImportSourceDocumentStatus::Staged;
                tx.commit().await.map_err(InfraError::from)?;
                return Ok(ImportDocumentReservation::Created(document));
            }
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(ImportDocumentReservation::Replayed(document));
        }
        let document = ImportSourceDocument {
            id: ImportSourceDocumentId::new(),
            tenant_id,
            source_system: source_system.to_string(),
            source_doc_no: source_doc_no.to_string(),
            batch_id,
            status: ImportSourceDocumentStatus::Staged,
            created_at: Utc::now(),
        };
        sqlx::query(
            "INSERT INTO import_source_document \
             (id,tenant_id,source_system,source_doc_no,batch_id,status,created_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(document.id.to_string())
        .bind(tenant_id.to_string())
        .bind(source_system)
        .bind(source_doc_no)
        .bind(batch_id.to_string())
        .bind(document.status.as_str())
        .bind(support::timestamp(document.created_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(ImportDocumentReservation::Created(document))
    }

    async fn source_document_status(
        &self,
        tenant_id: TenantId,
        source_system: &str,
        source_doc_no: &str,
    ) -> Result<Option<ImportSourceDocumentStatus>, DomainError> {
        let status: Option<String> = sqlx::query_scalar(
            "SELECT status FROM import_source_document \
             WHERE tenant_id=?1 AND source_system=?2 AND source_doc_no=?3",
        )
        .bind(tenant_id.to_string())
        .bind(source_system)
        .bind(source_doc_no)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        status
            .map(|value| {
                ImportSourceDocumentStatus::parse(&value)
                    .ok_or_else(|| DomainError::validation("无效来源单据状态"))
            })
            .transpose()
    }

    async fn find_candidates(
        &self,
        tenant_id: TenantId,
        query: &ImportCandidateQuery,
    ) -> Result<Vec<ImportMatchCandidate>, DomainError> {
        let needle = ImportMatcher::normalize(&query.name);
        let limit = query.limit.clamp(1, 10);
        let rows = match query.entity_type {
            ExternalEntityType::Sku => {
                sqlx::query(
                    "SELECT s.id AS target_id, g.name AS name, s.sku_code AS spec, \
                            COALESCE(su.name,u.name,'') AS unit_name, NULL AS brand, 0 AS category_matches \
                     FROM skus s JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
                     LEFT JOIN sku_units su ON su.tenant_id=s.tenant_id AND su.sku_id=s.id AND su.is_base=1 \
                     LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
                     WHERE s.tenant_id=?1 \
                       AND (instr(lower(g.name),?2)>0 OR instr(lower(s.sku_code),?2)>0) \
                     ORDER BY s.sku_code LIMIT ?3",
                )
                .bind(tenant_id.to_string())
                .bind(&needle)
                .bind(limit)
                .fetch_all(&self.pool)
                .await
                .map_err(InfraError::from)?
            }
            ExternalEntityType::Goods => {
                sqlx::query(
                    "SELECT id AS target_id, name, goods_code AS spec, '' AS unit_name, \
                            NULL AS brand, 0 AS category_matches \
                     FROM goods WHERE tenant_id=?1 \
                       AND (instr(lower(name),?2)>0 OR instr(lower(goods_code),?2)>0) \
                     ORDER BY goods_code LIMIT ?3",
                )
                .bind(tenant_id.to_string())
                .bind(&needle)
                .bind(limit)
                .fetch_all(&self.pool)
                .await
                .map_err(InfraError::from)?
            }
            ExternalEntityType::Partner => {
                sqlx::query(
                    "SELECT id AS target_id, name, code AS spec, '' AS unit_name, \
                            NULL AS brand, 0 AS category_matches \
                     FROM partners WHERE tenant_id=?1 \
                       AND (instr(lower(name),?2)>0 OR instr(lower(code),?2)>0) \
                     ORDER BY code LIMIT ?3",
                )
                .bind(tenant_id.to_string())
                .bind(&needle)
                .bind(limit)
                .fetch_all(&self.pool)
                .await
                .map_err(InfraError::from)?
            }
            ExternalEntityType::Warehouse => {
                sqlx::query(
                    "SELECT id AS target_id, name, code AS spec, '' AS unit_name, \
                            NULL AS brand, 0 AS category_matches \
                     FROM warehouses WHERE tenant_id=?1 \
                       AND (instr(lower(name),?2)>0 OR instr(lower(code),?2)>0) \
                     ORDER BY code LIMIT ?3",
                )
                .bind(tenant_id.to_string())
                .bind(&needle)
                .bind(limit)
                .fetch_all(&self.pool)
                .await
                .map_err(InfraError::from)?
            }
        };
        rows.iter()
            .map(map_candidate)
            .collect::<Result<_, _>>()
            .map_err(DomainError::from)
    }

    async fn unit_factor(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
        unit_name: &str,
    ) -> Result<Option<Rate6>, DomainError> {
        let raw: Option<i64> = sqlx::query_scalar(
            "SELECT factor_to_base FROM sku_units \
             WHERE tenant_id=?1 AND sku_id=?2 AND name=?3 AND active=1",
        )
        .bind(tenant_id.to_string())
        .bind(sku_id.to_string())
        .bind(unit_name)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        if let Some(raw) = raw {
            return Ok(Some(Rate6::from_raw(raw)));
        }
        // 兼容尚未建立 sku_units 的历史 SKU：回退到 SKU 自带单位与换算率。
        let fallback: Option<i64> = sqlx::query_scalar(
            "SELECT s.conversion_rate FROM skus s \
             JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             WHERE s.tenant_id=?1 AND s.id=?2 AND u.name=?3",
        )
        .bind(tenant_id.to_string())
        .bind(sku_id.to_string())
        .bind(unit_name)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(fallback.map(Rate6::from_raw))
    }

    async fn validate_target(
        &self,
        tenant_id: TenantId,
        entity_type: ExternalEntityType,
        target_id: uuid::Uuid,
    ) -> Result<bool, DomainError> {
        let exists = match entity_type {
            ExternalEntityType::Goods => {
                sqlx::query("SELECT 1 FROM goods WHERE tenant_id=?1 AND id=?2")
                    .bind(tenant_id.to_string())
                    .bind(target_id.to_string())
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(InfraError::from)?
            }
            ExternalEntityType::Sku => {
                sqlx::query("SELECT 1 FROM skus WHERE tenant_id=?1 AND id=?2")
                    .bind(tenant_id.to_string())
                    .bind(target_id.to_string())
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(InfraError::from)?
            }
            ExternalEntityType::Partner => {
                sqlx::query("SELECT 1 FROM partners WHERE tenant_id=?1 AND id=?2")
                    .bind(tenant_id.to_string())
                    .bind(target_id.to_string())
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(InfraError::from)?
            }
            ExternalEntityType::Warehouse => {
                sqlx::query("SELECT 1 FROM warehouses WHERE tenant_id=?1 AND id=?2")
                    .bind(tenant_id.to_string())
                    .bind(target_id.to_string())
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(InfraError::from)?
            }
        };
        Ok(exists.is_some())
    }

    async fn rollback(
        &self,
        tenant_id: TenantId,
        batch_id: ImportBatchId,
        status: ImportSourceDocumentStatus,
        now: DateTime<Utc>,
    ) -> Result<u64, DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let result = sqlx::query(
            "UPDATE import_batch SET status='rolled_back',finished_at=?4 \
             WHERE tenant_id=?1 AND id=?2 AND status<>'done' AND status<>'rolled_back'",
        )
        .bind(tenant_id.to_string())
        .bind(batch_id.to_string())
        .bind(status.as_str())
        .bind(support::timestamp(now))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let changed = result.rows_affected();
        if changed > 0 {
            sqlx::query("DELETE FROM import_staging WHERE tenant_id=?1 AND batch_id=?2")
                .bind(tenant_id.to_string())
                .bind(batch_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(InfraError::from)?;
            sqlx::query(
                "UPDATE import_source_document SET status=?3 \
                 WHERE tenant_id=?1 AND batch_id=?2",
            )
            .bind(tenant_id.to_string())
            .bind(batch_id.to_string())
            .bind(status.as_str())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            sqlx::query(
                "DELETE FROM external_entity_mapping \
                 WHERE tenant_id=?1 AND batch_id=?2",
            )
            .bind(tenant_id.to_string())
            .bind(batch_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(changed)
    }
}
