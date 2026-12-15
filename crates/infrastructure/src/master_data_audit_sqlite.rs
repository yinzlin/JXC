use chrono::{DateTime, Utc};
use jxc_domain::*;
use serde::Serialize;
use serde_json::Value;
use sqlx::{QueryBuilder, SqliteConnection, SqlitePool};
use uuid::Uuid;

use crate::{error::database_to_domain, sqlite::support};

pub(crate) async fn append_goods_audit(
    tx: &mut SqliteConnection,
    previous: &Goods,
    current: &Goods,
    actor: UserId,
    idempotency_key: &str,
    created_at: DateTime<Utc>,
) -> Result<(), DomainError> {
    let changes = changed_fields(&goods_audit_values(previous), &goods_audit_values(current));
    let operation = operation_for_active_change(previous.active, current.active);
    append_changes(
        tx,
        current.tenant_id,
        actor,
        operation,
        MasterDataAuditTargetType::Goods,
        current.id.as_uuid(),
        &changes,
        idempotency_key,
        created_at,
    )
    .await
}

pub(crate) async fn append_sku_audit(
    tx: &mut SqliteConnection,
    previous: &Sku,
    current: &Sku,
    actor: UserId,
    idempotency_key: &str,
    created_at: DateTime<Utc>,
) -> Result<(), DomainError> {
    let changes = changed_fields(&sku_audit_values(previous), &sku_audit_values(current));
    let operation = operation_for_active_change(previous.active, current.active);
    append_changes(
        tx,
        current.tenant_id,
        actor,
        operation,
        MasterDataAuditTargetType::Sku,
        current.id.as_uuid(),
        &changes,
        idempotency_key,
        created_at,
    )
    .await
}

fn operation_for_active_change(
    previous_active: bool,
    current_active: bool,
) -> MasterDataAuditOperation {
    match (previous_active, current_active) {
        (true, false) => MasterDataAuditOperation::Deactivate,
        (false, true) => MasterDataAuditOperation::Activate,
        _ => MasterDataAuditOperation::Update,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn append_snapshot_audit<T: Serialize>(
    tx: &mut SqliteConnection,
    previous: Option<&T>,
    current: Option<&T>,
    tenant_id: TenantId,
    actor: UserId,
    operation: MasterDataAuditOperation,
    target_type: MasterDataAuditTargetType,
    target_id: Uuid,
    idempotency_key: &str,
    created_at: DateTime<Utc>,
    removed_fields: &[&str],
) -> Result<(), DomainError> {
    let mut before = previous.map(|value| audit_entity_values(value, removed_fields));
    let mut after = current.map(|value| audit_entity_values(value, removed_fields));
    for values in [before.as_mut(), after.as_mut()].into_iter().flatten() {
        if let Some(image) = values.get_mut("image_url") {
            *image = sanitize_image_audit_value(image.clone());
        }
    }
    let changes = match (&before, &after) {
        (Some(before), Some(after)) => changed_fields(before, after),
        (Some(before), None) => before
            .iter()
            .map(|(field, value)| MasterDataAuditFieldChange {
                field: field.clone(),
                before: value.clone(),
                after: Value::Null,
            })
            .collect(),
        (None, Some(after)) => after
            .iter()
            .map(|(field, value)| MasterDataAuditFieldChange {
                field: field.clone(),
                before: Value::Null,
                after: value.clone(),
            })
            .collect(),
        (None, None) => Vec::new(),
    };
    append_changes(
        tx,
        tenant_id,
        actor,
        operation,
        target_type,
        target_id,
        &changes,
        idempotency_key,
        created_at,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn append_changes(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    actor: UserId,
    operation: MasterDataAuditOperation,
    target_type: MasterDataAuditTargetType,
    target_id: Uuid,
    changes: &[MasterDataAuditFieldChange],
    idempotency_key: &str,
    created_at: DateTime<Utc>,
) -> Result<(), DomainError> {
    if changes.is_empty() {
        return Ok(());
    }
    let detail = serde_json::json!({ "changes": changes });
    sqlx::query(
        "INSERT INTO master_data_audit_log \
         (id,tenant_id,operator_user_id,operate_type,target_type,target_id,diff_content,idempotency_key,created_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(tenant_id.to_string())
    .bind(actor.to_string())
    .bind(operation.as_str())
    .bind(target_type.as_str())
    .bind(target_id.to_string())
    .bind(detail.to_string())
    .bind(idempotency_key)
    .bind(support::timestamp(created_at))
    .execute(&mut *tx)
    .await
    .map_err(database_to_domain)?;
    Ok(())
}

pub(crate) async fn list(
    pool: &SqlitePool,
    tenant_id: TenantId,
    target_type: Option<MasterDataAuditTargetType>,
    target_id: Option<Uuid>,
    actor_user_id: Option<UserId>,
    limit: i64,
    offset: i64,
) -> Result<(Vec<MasterDataAuditLog>, i64), DomainError> {
    let mut count = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT COUNT(*) FROM master_data_audit_log a WHERE a.tenant_id=",
    );
    count.push_bind(tenant_id.to_string());
    push_filters(&mut count, target_type, target_id, actor_user_id);
    let total: i64 = count
        .build_query_scalar()
        .fetch_one(pool)
        .await
        .map_err(database_to_domain)?;

    let mut query = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT a.id,a.tenant_id,a.operator_user_id,u.display_name AS operator_name,\
                a.operate_type,a.target_type,a.target_id,a.diff_content,\
                a.idempotency_key,a.created_at \
         FROM master_data_audit_log a \
         LEFT JOIN users u ON u.tenant_id=a.tenant_id AND u.id=a.operator_user_id \
         WHERE a.tenant_id=",
    );
    query.push_bind(tenant_id.to_string());
    push_filters(&mut query, target_type, target_id, actor_user_id);
    query
        .push(" ORDER BY a.created_at DESC,a.id DESC LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);
    let rows = query
        .build()
        .fetch_all(pool)
        .await
        .map_err(database_to_domain)?;
    let items = rows.iter().map(map_row).collect::<Result<Vec<_>, _>>()?;
    Ok((items, total))
}

fn push_filters(
    query: &mut QueryBuilder<sqlx::Sqlite>,
    target_type: Option<MasterDataAuditTargetType>,
    target_id: Option<Uuid>,
    actor_user_id: Option<UserId>,
) {
    if let Some(value) = target_type {
        query
            .push(" AND a.target_type=")
            .push_bind(value.as_str().to_string());
    }
    if let Some(value) = target_id {
        query.push(" AND a.target_id=").push_bind(value.to_string());
    }
    if let Some(value) = actor_user_id {
        query
            .push(" AND a.operator_user_id=")
            .push_bind(value.to_string());
    }
}

fn map_row(row: &sqlx::sqlite::SqliteRow) -> Result<MasterDataAuditLog, DomainError> {
    let id = Uuid::parse_str(&support::text(row, "id")?).map_err(audit_data_error)?;
    let tenant_id = TenantId::from(
        Uuid::parse_str(&support::text(row, "tenant_id")?).map_err(audit_data_error)?,
    );
    let operator_user_id = support::optional_uuid(row, "operator_user_id")?.map(UserId::from);
    let operate_type = MasterDataAuditOperation::parse(&support::text(row, "operate_type")?)
        .ok_or_else(|| audit_data_error("未知审计操作类型"))?;
    let target_type = MasterDataAuditTargetType::parse(&support::text(row, "target_type")?)
        .ok_or_else(|| audit_data_error("未知审计目标类型"))?;
    let target_id = Uuid::parse_str(&support::text(row, "target_id")?).map_err(audit_data_error)?;
    let detail: Value =
        serde_json::from_str(&support::text(row, "diff_content")?).map_err(audit_data_error)?;
    let changes = serde_json::from_value(
        detail
            .get("changes")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    )
    .map_err(audit_data_error)?;
    Ok(MasterDataAuditLog {
        id,
        tenant_id,
        operator_user_id,
        operator_name: support::optional_text(row, "operator_name")?,
        operate_type,
        target_type,
        target_id,
        diff: changes,
        idempotency_key: support::optional_text(row, "idempotency_key")?,
        created_at: support::datetime(row, "created_at")?,
    })
}

fn audit_data_error(error: impl std::fmt::Display) -> DomainError {
    DomainError::infrastructure(format!("主数据审计数据损坏: {error}"))
}
