#![cfg(feature = "postgres")]

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use sqlx::{AssertSqlSafe, FromRow, PgPool};

use jxc_domain::*;

use crate::error::InfraError;

pub struct PgImportRepository {
    pool: PgPool,
}

impl PgImportRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, FromRow)]
struct BatchRow {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    source_system: String,
    scope: String,
    status: String,
    total_rows: i32,
    matched_rows: i32,
    conflict_rows: i32,
    created_by: Option<uuid::Uuid>,
    created_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, FromRow)]
struct StagingRow {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    batch_id: uuid::Uuid,
    row_no: i32,
    raw_json: serde_json::Value,
    row_status: String,
    target_sku_id: Option<uuid::Uuid>,
    target_partner_id: Option<uuid::Uuid>,
    target_warehouse_id: Option<uuid::Uuid>,
    match_score: Option<Decimal>,
    error_message: Option<String>,
}

#[derive(Debug, FromRow)]
struct DocumentRow {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    source_system: String,
    source_doc_no: String,
    batch_id: uuid::Uuid,
    status: String,
    created_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct CandidateRow {
    target_id: uuid::Uuid,
    name: String,
    spec: Option<String>,
    unit_name: Option<String>,
    brand: Option<String>,
    category_matches: i32,
}

fn map_batch(row: BatchRow) -> Result<ImportBatch, InfraError> {
    let status = ImportBatchStatus::parse(&row.status)
        .ok_or_else(|| InfraError::message("无效导入批次状态"))?;
    Ok(ImportBatch {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        source_system: row.source_system,
        scope: ImportScope::parse(&row.scope)?,
        status,
        total_rows: row.total_rows,
        matched_rows: row.matched_rows,
        conflict_rows: row.conflict_rows,
        created_by: row.created_by.map(Into::into),
        created_at: row.created_at,
        finished_at: row.finished_at,
    })
}

fn map_staging_row(row: StagingRow) -> Result<ImportStagingRow, InfraError> {
    let row_status = ImportRowStatus::parse(&row.row_status)
        .ok_or_else(|| InfraError::message("无效导入行状态"))?;
    let match_score = row
        .match_score
        .and_then(|value| (value * Decimal::from(10_000)).to_i64())
        .map(|value| value as i32);
    Ok(ImportStagingRow {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        batch_id: row.batch_id.into(),
        row_no: row.row_no,
        raw_json: row.raw_json,
        row_status,
        target_sku_id: row.target_sku_id.map(Into::into),
        target_partner_id: row.target_partner_id.map(Into::into),
        target_warehouse_id: row.target_warehouse_id.map(Into::into),
        match_score,
        error_message: row.error_message,
    })
}

fn map_document(row: DocumentRow) -> Result<ImportSourceDocument, InfraError> {
    let status = ImportSourceDocumentStatus::parse(&row.status)
        .ok_or_else(|| InfraError::message("无效来源单据状态"))?;
    Ok(ImportSourceDocument {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        source_system: row.source_system,
        source_doc_no: row.source_doc_no,
        batch_id: row.batch_id.into(),
        status,
        created_at: row.created_at,
    })
}

fn map_candidate(row: CandidateRow) -> ImportMatchCandidate {
    ImportMatchCandidate {
        target_id: row.target_id,
        name: row.name,
        spec: row.spec.unwrap_or_default(),
        unit_name: row.unit_name.unwrap_or_default(),
        brand: row.brand,
        category_matches: row.category_matches != 0,
        conversion_factor: None,
        score: 0,
    }
}

fn score_decimal(score: Option<i32>) -> Option<Decimal> {
    score.map(|value| Decimal::new(value as i64, 4))
}

#[async_trait]
impl ImportRepository for PgImportRepository {
    async fn create_batch(&self, batch: &ImportBatch) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO import_batch \
             (id,tenant_id,source_system,scope,status,total_rows,matched_rows,conflict_rows, \
              created_by,created_at,finished_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(batch.id.as_uuid())
        .bind(batch.tenant_id.as_uuid())
        .bind(&batch.source_system)
        .bind(batch.scope.as_str())
        .bind(batch.status.as_str())
        .bind(batch.total_rows)
        .bind(batch.matched_rows)
        .bind(batch.conflict_rows)
        .bind(batch.created_by.map(|id| id.as_uuid()))
        .bind(batch.created_at)
        .bind(batch.finished_at)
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
        let row: Option<BatchRow> = sqlx::query_as(AssertSqlSafe(
            "SELECT id,tenant_id,source_system,scope,status,total_rows,matched_rows, \
             conflict_rows,created_by,created_at,finished_at \
             FROM import_batch WHERE tenant_id=$1 AND id=$2",
        ))
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(map_batch).transpose().map_err(DomainError::from)
    }

    async fn list_batches(
        &self,
        tenant_id: TenantId,
        filter: ImportBatchFilter,
    ) -> Result<Page<ImportBatch>, DomainError> {
        let status = filter.status.map(|value| value.as_str().to_string());
        let total: i64 = sqlx::query_scalar(AssertSqlSafe(
            "SELECT COUNT(*) FROM import_batch \
             WHERE tenant_id=$1 AND ($2::text IS NULL OR status=$2)",
        ))
        .bind(tenant_id.as_uuid())
        .bind(&status)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows: Vec<BatchRow> = sqlx::query_as(AssertSqlSafe(
            "SELECT id,tenant_id,source_system,scope,status,total_rows,matched_rows, \
             conflict_rows,created_by,created_at,finished_at FROM import_batch \
             WHERE tenant_id=$1 AND ($2::text IS NULL OR status=$2) \
             ORDER BY created_at DESC, id DESC LIMIT $3 OFFSET $4",
        ))
        .bind(tenant_id.as_uuid())
        .bind(&status)
        .bind(filter.limit)
        .bind(filter.offset)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(Page {
            items: rows.into_iter().map(map_batch).collect::<Result<_, _>>()?,
            total,
        })
    }

    async fn update_batch(&self, batch: &ImportBatch) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE import_batch SET status=$3,total_rows=$4,matched_rows=$5, \
             conflict_rows=$6,finished_at=$7 WHERE tenant_id=$1 AND id=$2",
        )
        .bind(batch.tenant_id.as_uuid())
        .bind(batch.id.as_uuid())
        .bind(batch.status.as_str())
        .bind(batch.total_rows)
        .bind(batch.matched_rows)
        .bind(batch.conflict_rows)
        .bind(batch.finished_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn append_rows(&self, rows: &[ImportStagingRow]) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        for row in rows {
            sqlx::query(
                "INSERT INTO import_staging \
                 (id,tenant_id,batch_id,row_no,raw_json,row_status,target_sku_id, \
                  target_partner_id,target_warehouse_id,match_score,error_message) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
            )
            .bind(row.id.as_uuid())
            .bind(row.tenant_id.as_uuid())
            .bind(row.batch_id.as_uuid())
            .bind(row.row_no)
            .bind(sqlx::types::Json(&row.raw_json))
            .bind(row.row_status.as_str())
            .bind(row.target_sku_id.map(|id| id.as_uuid()))
            .bind(row.target_partner_id.map(|id| id.as_uuid()))
            .bind(row.target_warehouse_id.map(|id| id.as_uuid()))
            .bind(score_decimal(row.match_score))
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
        let rows: Vec<StagingRow> = sqlx::query_as(AssertSqlSafe(
            "SELECT id,tenant_id,batch_id,row_no,raw_json,row_status,target_sku_id, \
             target_partner_id,target_warehouse_id,match_score,error_message \
             FROM import_staging \
             WHERE tenant_id=$1 AND batch_id=$2 AND ($3::text IS NULL OR row_status=$3) \
             ORDER BY row_no",
        ))
        .bind(tenant_id.as_uuid())
        .bind(batch_id.as_uuid())
        .bind(&status)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.into_iter()
            .map(map_staging_row)
            .collect::<Result<_, _>>()
            .map_err(DomainError::from)
    }

    async fn update_row(&self, row: &ImportStagingRow) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE import_staging SET row_status=$4,target_sku_id=$5,target_partner_id=$6, \
             target_warehouse_id=$7,match_score=$8,error_message=$9 \
             WHERE tenant_id=$1 AND id=$2 AND batch_id=$3",
        )
        .bind(row.tenant_id.as_uuid())
        .bind(row.id.as_uuid())
        .bind(row.batch_id.as_uuid())
        .bind(row.row_status.as_str())
        .bind(row.target_sku_id.map(|id| id.as_uuid()))
        .bind(row.target_partner_id.map(|id| id.as_uuid()))
        .bind(row.target_warehouse_id.map(|id| id.as_uuid()))
        .bind(score_decimal(row.match_score))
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let existing: Option<DocumentRow> = sqlx::query_as(
            "SELECT id,tenant_id,source_system,source_doc_no,batch_id,status,created_at \
             FROM import_source_document \
             WHERE tenant_id=$1 AND source_system=$2 AND source_doc_no=$3 FOR UPDATE",
        )
        .bind(tenant_id.as_uuid())
        .bind(source_system)
        .bind(source_doc_no)
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if let Some(row) = existing {
            let document = map_document(row)?;
            if document.status == ImportSourceDocumentStatus::Imported {
                return Ok(ImportDocumentReservation::ImportedConflict(document));
            }
            if document.status == ImportSourceDocumentStatus::Reversed {
                sqlx::query(
                    "UPDATE import_source_document SET batch_id=$4,status='staged' \
                     WHERE tenant_id=$1 AND id=$2",
                )
                .bind(tenant_id.as_uuid())
                .bind(document.id.as_uuid())
                .bind(source_doc_no)
                .bind(batch_id.as_uuid())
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
        let inserted = sqlx::query(
            "INSERT INTO import_source_document \
             (id,tenant_id,source_system,source_doc_no,batch_id,status,created_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7) \
             ON CONFLICT (tenant_id,source_system,source_doc_no) DO NOTHING",
        )
        .bind(document.id.as_uuid())
        .bind(tenant_id.as_uuid())
        .bind(source_system)
        .bind(source_doc_no)
        .bind(batch_id.as_uuid())
        .bind(document.status.as_str())
        .bind(document.created_at)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if inserted.rows_affected() == 0 {
            let conflict: DocumentRow = sqlx::query_as(
                "SELECT id,tenant_id,source_system,source_doc_no,batch_id,status,created_at \
                 FROM import_source_document \
                 WHERE tenant_id=$1 AND source_system=$2 AND source_doc_no=$3",
            )
            .bind(tenant_id.as_uuid())
            .bind(source_system)
            .bind(source_doc_no)
            .fetch_one(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            let document = map_document(conflict)?;
            tx.commit().await.map_err(InfraError::from)?;
            return if document.status == ImportSourceDocumentStatus::Imported {
                Ok(ImportDocumentReservation::ImportedConflict(document))
            } else {
                Ok(ImportDocumentReservation::Replayed(document))
            };
        }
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
             WHERE tenant_id=$1 AND source_system=$2 AND source_doc_no=$3",
        )
        .bind(tenant_id.as_uuid())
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
        let limit = query.limit.clamp(1, 10) as i64;
        let rows: Vec<CandidateRow> = match query.entity_type {
            ExternalEntityType::Sku => {
                sqlx::query_as(
                    "SELECT s.id AS target_id, g.name AS name, s.sku_code AS spec, \
                            COALESCE(su.name,u.name,'') AS unit_name, NULL::text AS brand, 0 AS category_matches \
                     FROM skus s JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
                     LEFT JOIN sku_units su ON su.tenant_id=s.tenant_id AND su.sku_id=s.id AND su.is_base=TRUE \
                     LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
                     WHERE s.tenant_id=$1 \
                       AND (position(lower($2) in lower(g.name))>0 \
                            OR position(lower($2) in lower(s.sku_code))>0) \
                     ORDER BY s.sku_code LIMIT $3",
                )
                .bind(tenant_id.as_uuid())
                .bind(&needle)
                .bind(limit)
                .fetch_all(&self.pool)
                .await
                .map_err(InfraError::from)?
            }
            ExternalEntityType::Goods => {
                sqlx::query_as(
                    "SELECT id AS target_id, name, goods_code AS spec, ''::text AS unit_name, \
                            NULL::text AS brand, 0 AS category_matches \
                     FROM goods WHERE tenant_id=$1 \
                       AND (position(lower($2) in lower(name))>0 \
                            OR position(lower($2) in lower(goods_code))>0) \
                     ORDER BY goods_code LIMIT $3",
                )
                .bind(tenant_id.as_uuid())
                .bind(&needle)
                .bind(limit)
                .fetch_all(&self.pool)
                .await
                .map_err(InfraError::from)?
            }
            ExternalEntityType::Partner => {
                sqlx::query_as(
                    "SELECT id AS target_id, name, code AS spec, ''::text AS unit_name, \
                            NULL::text AS brand, 0 AS category_matches \
                     FROM partners WHERE tenant_id=$1 \
                       AND (position(lower($2) in lower(name))>0 \
                            OR position(lower($2) in lower(code))>0) \
                     ORDER BY code LIMIT $3",
                )
                .bind(tenant_id.as_uuid())
                .bind(&needle)
                .bind(limit)
                .fetch_all(&self.pool)
                .await
                .map_err(InfraError::from)?
            }
            ExternalEntityType::Warehouse => {
                sqlx::query_as(
                    "SELECT id AS target_id, name, code AS spec, ''::text AS unit_name, \
                            NULL::text AS brand, 0 AS category_matches \
                     FROM warehouses WHERE tenant_id=$1 \
                       AND (position(lower($2) in lower(name))>0 \
                            OR position(lower($2) in lower(code))>0) \
                     ORDER BY code LIMIT $3",
                )
                .bind(tenant_id.as_uuid())
                .bind(&needle)
                .bind(limit)
                .fetch_all(&self.pool)
                .await
                .map_err(InfraError::from)?
            }
        };
        Ok(rows.into_iter().map(map_candidate).collect())
    }

    async fn unit_factor(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
        unit_name: &str,
    ) -> Result<Option<Rate6>, DomainError> {
        let raw: Option<Decimal> = sqlx::query_scalar(
            "SELECT factor_to_base FROM sku_units \
             WHERE tenant_id=$1 AND sku_id=$2 AND name=$3 AND active=TRUE",
        )
        .bind(tenant_id.as_uuid())
        .bind(sku_id.as_uuid())
        .bind(unit_name)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        if raw.is_some() {
            return raw
                .map(Rate6::from_decimal)
                .transpose()
                .map_err(DomainError::from);
        }
        // 兼容尚未建立 sku_units 的历史 SKU：回退到 SKU 自带单位与换算率。
        let fallback: Option<Decimal> = sqlx::query_scalar(
            "SELECT s.conversion_rate FROM skus s \
             JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             WHERE s.tenant_id=$1 AND s.id=$2 AND u.name=$3",
        )
        .bind(tenant_id.as_uuid())
        .bind(sku_id.as_uuid())
        .bind(unit_name)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        fallback
            .map(Rate6::from_decimal)
            .transpose()
            .map_err(DomainError::from)
    }

    async fn validate_target(
        &self,
        tenant_id: TenantId,
        entity_type: ExternalEntityType,
        target_id: uuid::Uuid,
    ) -> Result<bool, DomainError> {
        let exists = match entity_type {
            ExternalEntityType::Goods => {
                sqlx::query("SELECT 1 FROM goods WHERE tenant_id=$1 AND id=$2")
                    .bind(tenant_id.as_uuid())
                    .bind(target_id)
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(InfraError::from)?
            }
            ExternalEntityType::Sku => {
                sqlx::query("SELECT 1 FROM skus WHERE tenant_id=$1 AND id=$2")
                    .bind(tenant_id.as_uuid())
                    .bind(target_id)
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(InfraError::from)?
            }
            ExternalEntityType::Partner => {
                sqlx::query("SELECT 1 FROM partners WHERE tenant_id=$1 AND id=$2")
                    .bind(tenant_id.as_uuid())
                    .bind(target_id)
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(InfraError::from)?
            }
            ExternalEntityType::Warehouse => {
                sqlx::query("SELECT 1 FROM warehouses WHERE tenant_id=$1 AND id=$2")
                    .bind(tenant_id.as_uuid())
                    .bind(target_id)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let result = sqlx::query(
            "UPDATE import_batch SET status='rolled_back',finished_at=$4 \
             WHERE tenant_id=$1 AND id=$2 AND status<>'done' AND status<>'rolled_back'",
        )
        .bind(tenant_id.as_uuid())
        .bind(batch_id.as_uuid())
        .bind(status.as_str())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let changed = result.rows_affected();
        if changed > 0 {
            sqlx::query("DELETE FROM import_staging WHERE tenant_id=$1 AND batch_id=$2")
                .bind(tenant_id.as_uuid())
                .bind(batch_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(InfraError::from)?;
            sqlx::query(
                "UPDATE import_source_document SET status=$3 \
                 WHERE tenant_id=$1 AND batch_id=$2",
            )
            .bind(tenant_id.as_uuid())
            .bind(batch_id.as_uuid())
            .bind(status.as_str())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            sqlx::query(
                "DELETE FROM external_entity_mapping \
                 WHERE tenant_id=$1 AND batch_id=$2",
            )
            .bind(tenant_id.as_uuid())
            .bind(batch_id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(changed)
    }
}
