use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_application::ActorContext;
use jxc_contracts::*;
use jxc_domain::DictionaryType;
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

fn actor(context: &AuthContext) -> ActorContext {
    context.actor
}

#[derive(Debug, Deserialize)]
pub struct DictionaryQuery {
    pub dictionary_type: Option<DictionaryType>,
}

pub async fn company(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<CompanyDto>>, ApiErrorResponse> {
    ok(state.foundation.company(actor(&context)).await?)
}

pub async fn save_company(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveCompanyRequest>,
) -> Result<Json<ApiResponse<CompanyDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .save_company(actor(&context), request, &key)
        .await?)
}

pub async fn list_departments(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<Vec<DepartmentDto>>>, ApiErrorResponse> {
    ok(state.foundation.list_departments(actor(&context)).await?)
}

pub async fn create_department(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveDepartmentRequest>,
) -> Result<Json<ApiResponse<DepartmentDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .save_department(actor(&context), None, request, &key)
        .await?)
}

pub async fn update_department(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveDepartmentRequest>,
) -> Result<Json<ApiResponse<DepartmentDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .save_department(actor(&context), Some(id.into()), request, &key)
        .await?)
}

pub async fn list_employees(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<Vec<EmployeeDto>>>, ApiErrorResponse> {
    ok(state.foundation.list_employees(actor(&context)).await?)
}

pub async fn create_employee(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveEmployeeRequest>,
) -> Result<Json<ApiResponse<EmployeeDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .save_employee(actor(&context), None, request, &key)
        .await?)
}

pub async fn update_employee(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveEmployeeRequest>,
) -> Result<Json<ApiResponse<EmployeeDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .save_employee(actor(&context), Some(id.into()), request, &key)
        .await?)
}

pub async fn list_unit_groups(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<Vec<UnitGroupDto>>>, ApiErrorResponse> {
    ok(state.foundation.list_unit_groups(actor(&context)).await?)
}

pub async fn create_unit_group(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveUnitGroupRequest>,
) -> Result<Json<ApiResponse<UnitGroupDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .save_unit_group(actor(&context), None, request, &key)
        .await?)
}

pub async fn update_unit_group(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveUnitGroupRequest>,
) -> Result<Json<ApiResponse<UnitGroupDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .save_unit_group(actor(&context), Some(id.into()), request, &key)
        .await?)
}

pub async fn list_dictionary_entries(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<DictionaryQuery>,
) -> Result<Json<ApiResponse<Vec<DictionaryEntryDto>>>, ApiErrorResponse> {
    ok(state
        .foundation
        .list_dictionary_entries(actor(&context), query.dictionary_type)
        .await?)
}

pub async fn create_dictionary_entry(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveDictionaryEntryRequest>,
) -> Result<Json<ApiResponse<DictionaryEntryDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .save_dictionary_entry(actor(&context), None, request, &key)
        .await?)
}

pub async fn update_dictionary_entry(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveDictionaryEntryRequest>,
) -> Result<Json<ApiResponse<DictionaryEntryDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .save_dictionary_entry(actor(&context), Some(id.into()), request, &key)
        .await?)
}

pub async fn list_settings(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<Vec<SystemSettingDto>>>, ApiErrorResponse> {
    ok(state.foundation.list_settings(actor(&context)).await?)
}

pub async fn save_setting(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(key): Path<String>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(mut request): Json<SaveSystemSettingRequest>,
) -> Result<Json<ApiResponse<SystemSettingDto>>, ApiErrorResponse> {
    request.setting_key = key;
    ok(state
        .foundation
        .save_setting(actor(&context), request, &idempotency_key)
        .await?)
}

pub async fn food_extension_state(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<FoodExtensionStateDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .food_extension_state(actor(&context))
        .await?)
}

pub async fn save_food_product_profile(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(product_id): Path<Uuid>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveFoodProductProfileRequest>,
) -> Result<Json<ApiResponse<FoodProductProfileDto>>, ApiErrorResponse> {
    ok(state
        .foundation
        .save_food_product_profile(actor(&context), product_id.into(), request, &key)
        .await?)
}

pub async fn foundation_options(
    State(state): State<AppState>,
) -> Result<Json<ApiResponse<FoundationOptionsDto>>, ApiErrorResponse> {
    ok(state.foundation.options())
}
