use axum::{
    Json,
    extract::{Extension, OriginalUri, Path, Query, State},
};
use jxc_application::ActorContext;
use jxc_contracts::*;
use jxc_domain::{
    AliasId, CategoryId, CategoryKind, NameOwnerKind, PartnerId, PartnerRole, ProductBarcodeId,
    ProductId, ProductPartnerLinkId, ProductUnitId, WarehouseId,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok, ok_page},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct ProductPartnerLinkQuery {
    pub product_id: Option<Uuid>,
    pub partner_id: Option<Uuid>,
    pub role: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct BarcodeLookupQuery {
    pub code: String,
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub keyword: Option<String>,
    pub kind: Option<String>,
    pub role: Option<String>,
    pub category_id: Option<Uuid>,
    pub goods_id: Option<Uuid>,
    #[serde(default)]
    pub include_descendants: bool,
    #[serde(default, deserialize_with = "deserialize_role_query")]
    pub roles: Option<Vec<String>>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn deserialize_role_query<'de, D>(deserializer: D) -> Result<Option<Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RoleQuery {
        One(String),
        Many(Vec<String>),
    }

    Ok(
        Option::<RoleQuery>::deserialize(deserializer)?.map(|value| match value {
            RoleQuery::One(value) => value
                .split(',')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .collect(),
            RoleQuery::Many(values) => values
                .into_iter()
                .flat_map(|value| {
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .collect(),
        }),
    )
}

fn actor(context: &AuthContext) -> ActorContext {
    context.actor
}

fn category_kind(value: &str) -> Result<CategoryKind, ApiErrorResponse> {
    match value {
        "product" => Ok(CategoryKind::Product),
        "partner" => Ok(CategoryKind::Partner),
        "warehouse" => Ok(CategoryKind::Warehouse),
        _ => Err(
            jxc_application::AppError::from(jxc_domain::DomainError::validation("分类类型无效"))
                .into(),
        ),
    }
}

fn category_kind_from_path(path: &str) -> Result<CategoryKind, ApiErrorResponse> {
    let kind = path
        .strip_prefix("/api/")
        .and_then(|value| value.split('/').next())
        .and_then(|value| value.strip_suffix("-categories"))
        .ok_or_else(|| -> ApiErrorResponse {
            jxc_application::AppError::from(jxc_domain::DomainError::validation("分类类型无效"))
                .into()
        })?;
    category_kind(kind)
}

fn owner_kind(value: &str) -> Result<NameOwnerKind, ApiErrorResponse> {
    match value {
        "product" | "products" => Ok(NameOwnerKind::Product),
        "partner" | "partners" => Ok(NameOwnerKind::Partner),
        "warehouse" | "warehouses" => Ok(NameOwnerKind::Warehouse),
        _ => Err(
            jxc_application::AppError::from(jxc_domain::DomainError::validation("资料类型无效"))
                .into(),
        ),
    }
}

fn owner_kind_from_path(path: &str) -> Result<NameOwnerKind, ApiErrorResponse> {
    let owner = path
        .strip_prefix("/api/")
        .and_then(|value| value.split('/').next())
        .ok_or_else(|| -> ApiErrorResponse {
            jxc_application::AppError::from(jxc_domain::DomainError::validation("资料类型无效"))
                .into()
        })?;
    owner_kind(owner)
}

fn partner_role(value: &str) -> Result<PartnerRole, ApiErrorResponse> {
    match value {
        "supplier" => Ok(PartnerRole::Supplier),
        "customer" => Ok(PartnerRole::Customer),
        _ => Err(
            jxc_application::AppError::from(jxc_domain::DomainError::validation(
                "往来单位角色无效",
            ))
            .into(),
        ),
    }
}

pub async fn list_products(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ListQuery>,
) -> Result<Json<ApiResponse<Page<ProductDto>>>, ApiErrorResponse> {
    ok_page(
        state
            .master_data
            .list_products(
                actor(&context),
                query.keyword,
                query.category_id.map(Into::into),
                query.include_descendants,
                query.limit,
                query.offset,
            )
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn create_product(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateProductRequest>,
) -> Result<Json<ApiResponse<ProductDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .create_product(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn get_product(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<ProductDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .get_product(actor(&context), ProductId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_product(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateProductRequest>,
) -> Result<Json<ApiResponse<ProductDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .update_product(
            actor(&context),
            ProductId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_product(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<ProductDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .delete_product(
            actor(&context),
            ProductId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn list_warehouses(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ListQuery>,
) -> Result<Json<ApiResponse<Page<WarehouseDto>>>, ApiErrorResponse> {
    ok_page(
        state
            .master_data
            .list_warehouses(
                actor(&context),
                query.keyword,
                query.category_id.map(Into::into),
                query.include_descendants,
                query.limit,
                query.offset,
            )
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn create_warehouse(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateWarehouseRequest>,
) -> Result<Json<ApiResponse<WarehouseDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .create_warehouse(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn get_warehouse(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<WarehouseDto>>, ApiErrorResponse> {
    let warehouse = state
        .master_data
        .get_warehouse(actor(&context), WarehouseId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?;
    ok(warehouse)
}

pub async fn update_warehouse(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateWarehouseRequest>,
) -> Result<Json<ApiResponse<WarehouseDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .update_warehouse(
            actor(&context),
            WarehouseId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_warehouse(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<WarehouseDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .delete_warehouse(
            actor(&context),
            WarehouseId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn list_partners(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ListQuery>,
) -> Result<Json<ApiResponse<Page<PartnerDto>>>, ApiErrorResponse> {
    let mut roles = query.roles.unwrap_or_default();
    if let Some(role) = query.role {
        roles.push(role);
    }
    let roles = (!roles.is_empty()).then_some(roles);
    ok_page(
        state
            .master_data
            .list_partners(
                actor(&context),
                query.kind,
                roles,
                query.keyword,
                query.category_id.map(Into::into),
                query.include_descendants,
                query.limit,
                query.offset,
            )
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn create_partner(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreatePartnerRequest>,
) -> Result<Json<ApiResponse<PartnerDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .create_partner(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn get_partner(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<PartnerDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .get_partner(actor(&context), PartnerId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_partner(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<PartnerDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .delete_partner(
            actor(&context),
            PartnerId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_partner(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdatePartnerRequest>,
) -> Result<Json<ApiResponse<PartnerDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .update_partner(
            actor(&context),
            PartnerId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn list_categories(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    OriginalUri(uri): OriginalUri,
) -> Result<Json<ApiResponse<Vec<CategoryDto>>>, ApiErrorResponse> {
    ok(state
        .catalog
        .list_categories(actor(&context), category_kind_from_path(uri.path())?)
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn create_category(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    OriginalUri(uri): OriginalUri,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(mut request): Json<CreateCategoryRequest>,
) -> Result<Json<ApiResponse<CategoryDto>>, ApiErrorResponse> {
    let kind = category_kind_from_path(uri.path())?;
    request.kind = kind.as_str().into();
    ok(state
        .catalog
        .create_category(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_category(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateCategoryRequest>,
) -> Result<Json<ApiResponse<CategoryDto>>, ApiErrorResponse> {
    ok(state
        .catalog
        .update_category(
            actor(&context),
            category_kind_from_path(uri.path())?,
            CategoryId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_category(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<()>>, ApiErrorResponse> {
    ok(state
        .catalog
        .delete_category(
            actor(&context),
            category_kind_from_path(uri.path())?,
            CategoryId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn reorder_category(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    OriginalUri(uri): OriginalUri,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<ReorderCategoryRequest>,
) -> Result<Json<ApiResponse<Vec<CategoryDto>>>, ApiErrorResponse> {
    ok(state
        .catalog
        .reorder_category(
            actor(&context),
            category_kind_from_path(uri.path())?,
            CategoryId::from(request.category_id),
            CategoryId::from(request.sibling_id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn list_product_units(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(product_id): Path<Uuid>,
) -> Result<Json<ApiResponse<Vec<ProductUnitDto>>>, ApiErrorResponse> {
    ok(state
        .catalog
        .list_units(actor(&context), ProductId::from(product_id))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn create_product_unit(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(product_id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateProductUnitRequest>,
) -> Result<Json<ApiResponse<ProductUnitDto>>, ApiErrorResponse> {
    ok(state
        .catalog
        .create_unit(
            actor(&context),
            ProductId::from(product_id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_product_unit(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path((product_id, unit_id)): Path<(Uuid, Uuid)>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateProductUnitRequest>,
) -> Result<Json<ApiResponse<ProductUnitDto>>, ApiErrorResponse> {
    ok(state
        .catalog
        .update_unit(
            actor(&context),
            ProductId::from(product_id),
            ProductUnitId::from(unit_id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn set_display_alias(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<DisplayAliasRequest>,
) -> Result<Json<ApiResponse<Option<AliasDto>>>, ApiErrorResponse> {
    ok(state
        .catalog
        .set_display_alias(
            actor(&context),
            owner_kind_from_path(uri.path())?,
            id,
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn list_aliases(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<Uuid>,
    Query(query): Query<ListQuery>,
) -> Result<Json<ApiResponse<jxc_contracts::Page<AliasDto>>>, ApiErrorResponse> {
    ok_page(
        state
            .catalog
            .list_aliases(
                actor(&context),
                owner_kind_from_path(uri.path())?,
                id,
                query.goods_id,
                query.limit,
                query.offset,
            )
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn create_alias(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateAliasRequest>,
) -> Result<Json<ApiResponse<AliasDto>>, ApiErrorResponse> {
    ok(state
        .catalog
        .create_alias(
            actor(&context),
            owner_kind_from_path(uri.path())?,
            id,
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_alias(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    OriginalUri(uri): OriginalUri,
    Path((id, alias_id)): Path<(Uuid, Uuid)>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateAliasRequest>,
) -> Result<Json<ApiResponse<AliasDto>>, ApiErrorResponse> {
    ok(state
        .catalog
        .update_alias(
            actor(&context),
            owner_kind_from_path(uri.path())?,
            id,
            AliasId::from(alias_id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_alias(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    OriginalUri(uri): OriginalUri,
    Path((id, alias_id)): Path<(Uuid, Uuid)>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<serde_json::Value>>, ApiErrorResponse> {
    state
        .catalog
        .delete_alias(
            actor(&context),
            owner_kind_from_path(uri.path())?,
            id,
            AliasId::from(alias_id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?;
    ok(serde_json::json!({ "deleted": true }))
}

pub async fn list_product_barcodes(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<Vec<ProductBarcodeDto>>>, ApiErrorResponse> {
    ok(state
        .catalog
        .list_product_barcodes(actor(&context), ProductId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn create_product_barcode(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateProductBarcodeRequest>,
) -> Result<Json<ApiResponse<ProductBarcodeDto>>, ApiErrorResponse> {
    ok(state
        .catalog
        .create_product_barcode(
            actor(&context),
            ProductId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_product_barcode(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path((id, barcode_id)): Path<(Uuid, Uuid)>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateProductBarcodeRequest>,
) -> Result<Json<ApiResponse<ProductBarcodeDto>>, ApiErrorResponse> {
    ok(state
        .catalog
        .update_product_barcode(
            actor(&context),
            ProductId::from(id),
            ProductBarcodeId::from(barcode_id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_product_barcode(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path((id, barcode_id)): Path<(Uuid, Uuid)>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<serde_json::Value>>, ApiErrorResponse> {
    state
        .catalog
        .delete_product_barcode(
            actor(&context),
            ProductId::from(id),
            ProductBarcodeId::from(barcode_id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?;
    ok(serde_json::json!({ "deleted": true }))
}

pub async fn resolve_product_by_barcode(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<BarcodeLookupQuery>,
) -> Result<Json<ApiResponse<ProductDto>>, ApiErrorResponse> {
    ok(state
        .catalog
        .resolve_product_by_barcode(actor(&context), &query.code)
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn export_product_barcodes(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<Vec<ProductBarcodeExportRow>>>, ApiErrorResponse> {
    ok(state
        .catalog
        .export_product_barcodes(actor(&context))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn import_product_barcodes(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<ProductBarcodeImportRequest>,
) -> Result<Json<ApiResponse<ProductBarcodeImportReport>>, ApiErrorResponse> {
    ok(state
        .catalog
        .import_product_barcodes(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn list_product_partner_links(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ProductPartnerLinkQuery>,
) -> Result<Json<ApiResponse<jxc_contracts::Page<ProductPartnerLinkDto>>>, ApiErrorResponse> {
    let role = query.role.as_deref().map(partner_role).transpose()?;
    ok_page(
        state
            .catalog
            .list_product_partner_links(
                actor(&context),
                query.product_id.map(Into::into),
                query.partner_id.map(Into::into),
                role,
                query.limit,
                query.offset,
            )
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn create_product_partner_link(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateProductPartnerLinkRequest>,
) -> Result<Json<ApiResponse<ProductPartnerLinkDto>>, ApiErrorResponse> {
    ok(state
        .catalog
        .create_product_partner_link(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_product_partner_link(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateProductPartnerLinkRequest>,
) -> Result<Json<ApiResponse<ProductPartnerLinkDto>>, ApiErrorResponse> {
    ok(state
        .catalog
        .update_product_partner_link(
            actor(&context),
            ProductPartnerLinkId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_product_partner_link(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<()>>, ApiErrorResponse> {
    ok(state
        .catalog
        .delete_product_partner_link(
            actor(&context),
            ProductPartnerLinkId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

/// GET /api/sku-sequence — 返回当前租户的 SKU 序列状态（供前端预警横幅）。
pub async fn sku_sequence(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<jxc_domain::SkuSequenceStatus>>, ApiErrorResponse> {
    ok(state
        .master_data
        .sku_status(actor(&context).tenant_id)
        .await
        .map_err(ApiErrorResponse::from)?)
}

#[cfg(test)]
mod tests {
    use super::{category_kind_from_path, deserialize_role_query, owner_kind_from_path};
    use jxc_domain::{CategoryKind, NameOwnerKind};

    #[test]
    fn category_kind_comes_from_the_public_flat_route() {
        assert_eq!(
            category_kind_from_path("/api/product-categories").unwrap(),
            CategoryKind::Product
        );
        assert_eq!(
            category_kind_from_path("/api/partner-categories").unwrap(),
            CategoryKind::Partner
        );
        assert_eq!(
            category_kind_from_path("/api/warehouse-categories").unwrap(),
            CategoryKind::Warehouse
        );
        assert!(category_kind_from_path("/api/unknown-categories").is_err());
        assert_eq!(
            category_kind_from_path("/api/warehouse-categories/123").unwrap(),
            CategoryKind::Warehouse
        );
        assert_eq!(
            owner_kind_from_path("/api/products/123/aliases").unwrap(),
            NameOwnerKind::Product
        );
        assert_eq!(
            owner_kind_from_path("/api/partners/123/aliases/456").unwrap(),
            NameOwnerKind::Partner
        );
        assert_eq!(
            owner_kind_from_path("/api/warehouses/123/display-alias").unwrap(),
            NameOwnerKind::Warehouse
        );
    }

    #[test]
    fn role_query_accepts_single_repeated_and_comma_separated_values() {
        #[derive(serde::Deserialize)]
        struct Query {
            #[serde(deserialize_with = "deserialize_role_query")]
            roles: Option<Vec<String>>,
        }
        let single: Query =
            serde_json::from_value(serde_json::json!({ "roles": "supplier" })).unwrap();
        let comma: Query = serde_json::from_value(serde_json::json!({
            "roles": "supplier, customer"
        }))
        .unwrap();
        let repeated: Query = serde_json::from_value(serde_json::json!({
            "roles": ["supplier", "customer"]
        }))
        .unwrap();
        assert_eq!(single.roles.unwrap(), ["supplier"]);
        assert_eq!(comma.roles.unwrap(), ["supplier", "customer"]);
        assert_eq!(repeated.roles.unwrap(), ["supplier", "customer"]);
    }
}
