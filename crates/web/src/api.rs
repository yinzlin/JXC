use std::time::Duration;

use jxc_contracts::*;
use reqwest::{Client, Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

const API_BASE: &str = match option_env!("JXC_API_BASE_URL") {
    Some(value) => value,
    None => "",
};
const API_TIMEOUT: Duration = Duration::from_secs(15);

#[cfg(target_arch = "wasm32")]
use futures_util::future::{Either, select};
#[cfg(target_arch = "wasm32")]
use gloo_timers::future::sleep;
#[cfg(target_arch = "wasm32")]
use std::future::Future;
#[cfg(target_arch = "wasm32")]
use std::pin::pin;

#[derive(Clone, Default)]
pub struct ApiClient {
    client: Client,
}

impl ApiClient {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Self {
        Self {
            client: Client::builder()
                .timeout(API_TIMEOUT)
                .build()
                .expect("HTTP 客户端配置应有效"),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn new() -> Self {
        Self {
            client: Client::builder().build().expect("HTTP 客户端配置应有效"),
        }
    }

    pub async fn login(&self, username: String, password: String) -> Result<CurrentUser, String> {
        let response: LoginResponse = self
            .send(
                Method::POST,
                "/api/auth/login",
                Some(json!({ "username": username, "password": password })),
                false,
            )
            .await?;
        Ok(response.user)
    }

    pub async fn logout(&self) -> Result<(), String> {
        self.send::<Value>(Method::POST, "/api/auth/logout", None, true)
            .await
            .map(|_| ())
    }

    pub async fn change_password(
        &self,
        current_password: String,
        new_password: String,
    ) -> Result<(), String> {
        self.send::<Value>(
            Method::POST,
            "/api/auth/password",
            Some(json!({ "current_password": current_password, "new_password": new_password })),
            true,
        )
        .await
        .map(|_| ())
    }

    pub async fn me(&self) -> Result<CurrentUser, String> {
        self.send(Method::GET, "/api/auth/me", None, true).await
    }

    pub async fn products(&self, keyword: &str) -> Result<Page<ProductDto>, String> {
        self.products_page(keyword, 100, 0).await
    }

    pub async fn products_page(
        &self,
        keyword: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Page<ProductDto>, String> {
        self.products_filtered(keyword, None, false, limit, offset)
            .await
    }

    pub async fn products_filtered(
        &self,
        keyword: &str,
        category_id: Option<Uuid>,
        include_descendants: bool,
        limit: i64,
        offset: i64,
    ) -> Result<Page<ProductDto>, String> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        add_search_query(&mut query, keyword);
        if let Some(id) = category_id {
            query.push(("category_id", id.to_string()));
            query.push(("include_descendants", include_descendants.to_string()));
        }
        self.get_page("/api/products", &query).await
    }

    pub async fn product(&self, id: Uuid) -> Result<ProductDto, String> {
        self.send(Method::GET, &format!("/api/products/{id}"), None, true)
            .await
    }

    pub async fn create_product(
        &self,
        request: CreateProductRequest,
    ) -> Result<ProductDto, String> {
        self.write(Method::POST, "/api/products", request).await
    }

    pub async fn update_product(
        &self,
        id: Uuid,
        request: UpdateProductRequest,
    ) -> Result<ProductDto, String> {
        self.write(Method::PUT, &format!("/api/products/{id}"), request)
            .await
    }

    pub async fn delete_product(&self, id: Uuid) -> Result<ProductDto, String> {
        self.send(Method::DELETE, &format!("/api/products/{id}"), None, true)
            .await
    }

    // ============ 价格策略 ============

    pub async fn price_strategies_for_sku(
        &self,
        kind: Option<String>,
        sku_id: Option<Uuid>,
    ) -> Result<Vec<PriceStrategyDto>, String> {
        let mut query: Vec<(&str, String)> = Vec::new();
        if let Some(k) = &kind {
            query.push(("kind", k.clone()));
        }
        if let Some(id) = sku_id {
            query.push(("sku_id", id.to_string()));
        }
        let path = if query.is_empty() {
            "/api/price-strategies".to_string()
        } else {
            let encoded = query
                .iter()
                .map(|(key, value)| format!("{key}={value}"))
                .collect::<Vec<_>>()
                .join("&");
            format!("/api/price-strategies?{encoded}")
        };
        self.send(Method::GET, &path, None, true).await
    }

    pub async fn create_price_strategy(
        &self,
        request: CreatePriceStrategyRequest,
    ) -> Result<PriceStrategyDto, String> {
        self.write(Method::POST, "/api/price-strategies", request)
            .await
    }

    pub async fn update_price_strategy(
        &self,
        id: String,
        request: UpdatePriceStrategyRequest,
    ) -> Result<PriceStrategyDto, String> {
        self.write(Method::PUT, &format!("/api/price-strategies/{id}"), request)
            .await
    }

    pub async fn delete_price_strategy(&self, id: String) -> Result<(), String> {
        self.send(
            Method::DELETE,
            &format!("/api/price-strategies/{id}"),
            None,
            true,
        )
        .await
    }

    pub async fn warehouses(&self, keyword: &str) -> Result<Page<WarehouseDto>, String> {
        self.warehouses_page(keyword, 100, 0).await
    }

    pub async fn warehouses_page(
        &self,
        keyword: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Page<WarehouseDto>, String> {
        self.warehouses_filtered(keyword, None, false, limit, offset)
            .await
    }

    pub async fn warehouses_filtered(
        &self,
        keyword: &str,
        category_id: Option<Uuid>,
        include_descendants: bool,
        limit: i64,
        offset: i64,
    ) -> Result<Page<WarehouseDto>, String> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        add_search_query(&mut query, keyword);
        if let Some(id) = category_id {
            query.push(("category_id", id.to_string()));
            query.push(("include_descendants", include_descendants.to_string()));
        }
        self.get_page("/api/warehouses", &query).await
    }

    pub async fn warehouse(&self, id: Uuid) -> Result<WarehouseDto, String> {
        self.send(Method::GET, &format!("/api/warehouses/{id}"), None, true)
            .await
    }

    pub async fn create_warehouse(
        &self,
        request: CreateWarehouseRequest,
    ) -> Result<WarehouseDto, String> {
        self.write(Method::POST, "/api/warehouses", request).await
    }

    pub async fn update_warehouse(
        &self,
        id: Uuid,
        request: UpdateWarehouseRequest,
    ) -> Result<WarehouseDto, String> {
        self.write(Method::PUT, &format!("/api/warehouses/{id}"), request)
            .await
    }

    pub async fn delete_warehouse(&self, id: Uuid) -> Result<WarehouseDto, String> {
        self.send(Method::DELETE, &format!("/api/warehouses/{id}"), None, true)
            .await
    }

    pub async fn partners(&self, keyword: &str) -> Result<Page<PartnerDto>, String> {
        self.partners_page(keyword, 100, 0).await
    }

    pub async fn partners_page(
        &self,
        keyword: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Page<PartnerDto>, String> {
        self.partners_filtered(keyword, None, None, false, limit, offset)
            .await
    }

    pub async fn partners_filtered(
        &self,
        keyword: &str,
        roles: Option<&[String]>,
        category_id: Option<Uuid>,
        include_descendants: bool,
        limit: i64,
        offset: i64,
    ) -> Result<Page<PartnerDto>, String> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        add_search_query(&mut query, keyword);
        if let Some(roles) = roles.filter(|roles| !roles.is_empty()) {
            if roles.len() == 1 {
                query.push(("role", roles[0].clone()));
            } else {
                query.push(("roles", roles.join(",")));
            }
        }
        if let Some(id) = category_id {
            query.push(("category_id", id.to_string()));
            query.push(("include_descendants", include_descendants.to_string()));
        }
        self.get_page("/api/partners", &query).await
    }

    pub async fn partner(&self, id: Uuid) -> Result<PartnerDto, String> {
        self.send(Method::GET, &format!("/api/partners/{id}"), None, true)
            .await
    }

    pub async fn create_partner(
        &self,
        request: CreatePartnerRequest,
    ) -> Result<PartnerDto, String> {
        self.write(Method::POST, "/api/partners", request).await
    }

    pub async fn update_partner(
        &self,
        id: Uuid,
        request: UpdatePartnerRequest,
    ) -> Result<PartnerDto, String> {
        self.write(Method::PUT, &format!("/api/partners/{id}"), request)
            .await
    }

    pub async fn delete_partner(&self, id: Uuid) -> Result<PartnerDto, String> {
        self.send(Method::DELETE, &format!("/api/partners/{id}"), None, true)
            .await
    }

    pub async fn categories(&self, kind: &str) -> Result<Vec<CategoryDto>, String> {
        self.send(Method::GET, &format!("/api/{kind}-categories"), None, true)
            .await
    }

    pub async fn create_category(
        &self,
        kind: &str,
        request: CreateCategoryRequest,
    ) -> Result<CategoryDto, String> {
        self.write(Method::POST, &format!("/api/{kind}-categories"), request)
            .await
    }

    pub async fn update_category(
        &self,
        kind: &str,
        id: Uuid,
        request: UpdateCategoryRequest,
    ) -> Result<CategoryDto, String> {
        self.write(
            Method::PUT,
            &format!("/api/{kind}-categories/{id}"),
            request,
        )
        .await
    }

    pub async fn delete_category(&self, kind: &str, id: Uuid) -> Result<(), String> {
        self.send::<Value>(
            Method::DELETE,
            &format!("/api/{kind}-categories/{id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    pub async fn reorder_category(
        &self,
        kind: &str,
        category_id: Uuid,
        sibling_id: Uuid,
    ) -> Result<Vec<CategoryDto>, String> {
        self.write(
            Method::POST,
            &format!("/api/{kind}-categories/reorder"),
            ReorderCategoryRequest {
                category_id,
                sibling_id,
            },
        )
        .await
    }

    pub async fn company(&self) -> Result<CompanyDto, String> {
        self.send(Method::GET, "/api/company", None, true).await
    }

    pub async fn save_company(&self, request: SaveCompanyRequest) -> Result<CompanyDto, String> {
        self.write(Method::PUT, "/api/company", request).await
    }

    pub async fn departments(&self) -> Result<Vec<DepartmentDto>, String> {
        self.send(Method::GET, "/api/departments", None, true).await
    }

    pub async fn create_department(
        &self,
        request: SaveDepartmentRequest,
    ) -> Result<DepartmentDto, String> {
        self.write(Method::POST, "/api/departments", request).await
    }

    pub async fn update_department(
        &self,
        id: Uuid,
        request: SaveDepartmentRequest,
    ) -> Result<DepartmentDto, String> {
        self.write(Method::PUT, &format!("/api/departments/{id}"), request)
            .await
    }

    pub async fn employees(&self) -> Result<Vec<EmployeeDto>, String> {
        self.send(Method::GET, "/api/employees", None, true).await
    }

    pub async fn create_employee(
        &self,
        request: SaveEmployeeRequest,
    ) -> Result<EmployeeDto, String> {
        self.write(Method::POST, "/api/employees", request).await
    }

    pub async fn update_employee(
        &self,
        id: Uuid,
        request: SaveEmployeeRequest,
    ) -> Result<EmployeeDto, String> {
        self.write(Method::PUT, &format!("/api/employees/{id}"), request)
            .await
    }

    pub async fn unit_groups(&self) -> Result<Vec<UnitGroupDto>, String> {
        self.send(Method::GET, "/api/unit-groups", None, true).await
    }

    pub async fn create_unit_group(
        &self,
        request: SaveUnitGroupRequest,
    ) -> Result<UnitGroupDto, String> {
        self.write(Method::POST, "/api/unit-groups", request).await
    }

    pub async fn update_unit_group(
        &self,
        id: Uuid,
        request: SaveUnitGroupRequest,
    ) -> Result<UnitGroupDto, String> {
        self.write(Method::PUT, &format!("/api/unit-groups/{id}"), request)
            .await
    }

    pub async fn dictionary_entries(&self) -> Result<Vec<DictionaryEntryDto>, String> {
        self.send(Method::GET, "/api/dictionaries", None, true)
            .await
    }

    pub async fn create_dictionary_entry(
        &self,
        request: SaveDictionaryEntryRequest,
    ) -> Result<DictionaryEntryDto, String> {
        self.write(Method::POST, "/api/dictionaries", request).await
    }

    pub async fn update_dictionary_entry(
        &self,
        id: Uuid,
        request: SaveDictionaryEntryRequest,
    ) -> Result<DictionaryEntryDto, String> {
        self.write(Method::PUT, &format!("/api/dictionaries/{id}"), request)
            .await
    }

    pub async fn settings(&self) -> Result<Vec<SystemSettingDto>, String> {
        self.send(Method::GET, "/api/settings", None, true).await
    }

    pub async fn save_setting(
        &self,
        key: &str,
        request: SaveSystemSettingRequest,
    ) -> Result<SystemSettingDto, String> {
        self.write(Method::PUT, &format!("/api/settings/{key}"), request)
            .await
    }

    pub async fn costing_method_changes(
        &self,
        status: Option<&str>,
    ) -> Result<Page<CostingMethodChangeDto>, String> {
        let path = match status {
            Some(value) => format!("/api/costing-method-changes?status={value}&limit=100&offset=0"),
            None => "/api/costing-method-changes?limit=100&offset=0".to_string(),
        };
        self.send(Method::GET, &path, None, true).await
    }

    pub async fn request_costing_method_change(
        &self,
        request: RequestCostingMethodChange,
    ) -> Result<CostingMethodChangeDto, String> {
        self.write(Method::POST, "/api/costing-method-changes", request)
            .await
    }

    pub async fn decide_costing_method_change(
        &self,
        id: &str,
        request: DecideCostingMethodChange,
    ) -> Result<CostingMethodChangeDto, String> {
        self.write(
            Method::POST,
            &format!("/api/costing-method-changes/{id}/decide"),
            request,
        )
        .await
    }

    pub async fn month_end_closings(
        &self,
        period: Option<&str>,
        warehouse_id: Option<&str>,
        sku_id: Option<&str>,
    ) -> Result<Page<MonthEndClosingDto>, String> {
        let mut query = vec![("limit", "100".to_string()), ("offset", "0".to_string())];
        if let Some(value) = period.map(str::trim).filter(|value| !value.is_empty()) {
            query.push(("period", value.to_string()));
        }
        if let Some(value) = warehouse_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            query.push(("warehouse_id", value.to_string()));
        }
        if let Some(value) = sku_id.map(str::trim).filter(|value| !value.is_empty()) {
            query.push(("sku_id", value.to_string()));
        }
        self.get_page("/api/month-end-closings", &query).await
    }

    pub async fn calculate_month_end_closing(
        &self,
        request: CreateMonthEndClosingRequest,
    ) -> Result<MonthEndClosingDto, String> {
        self.write(Method::POST, "/api/month-end-closings", request)
            .await
    }

    pub async fn month_end_closing_action(
        &self,
        id: &str,
        action: &str,
        reason: Option<String>,
    ) -> Result<MonthEndClosingDto, String> {
        self.write(
            Method::POST,
            &format!("/api/month-end-closings/{id}/{action}"),
            ChangeMonthEndClosingRequest { reason },
        )
        .await
    }

    pub async fn import_batches(
        &self,
        status: Option<&str>,
    ) -> Result<Page<ImportBatchDto>, String> {
        let mut query = vec![("limit", "100".to_string()), ("offset", "0".to_string())];
        if let Some(value) = status.filter(|value| !value.trim().is_empty()) {
            query.push(("status", value.to_string()));
        }
        self.get_page("/api/import-batches", &query).await
    }

    pub async fn create_import_batch(
        &self,
        request: CreateImportBatchRequest,
    ) -> Result<ImportBatchDto, String> {
        self.write(Method::POST, "/api/import-batches", request)
            .await
    }

    pub async fn append_import_rows(
        &self,
        id: &str,
        rows: Vec<serde_json::Value>,
    ) -> Result<ImportBatchDto, String> {
        self.write(
            Method::POST,
            &format!("/api/import-batches/{id}/rows"),
            AppendImportRowsRequest { rows },
        )
        .await
    }

    pub async fn import_batch_rows(
        &self,
        id: &str,
        status: Option<&str>,
    ) -> Result<Vec<ImportStagingRowDto>, String> {
        let path = match status.filter(|value| !value.trim().is_empty()) {
            Some(value) => format!("/api/import-batches/{id}/rows?status={value}"),
            None => format!("/api/import-batches/{id}/rows"),
        };
        self.send(Method::GET, &path, None, true).await
    }

    pub async fn run_import_matching(&self, id: &str) -> Result<ImportBatchDto, String> {
        self.write(
            Method::POST,
            &format!("/api/import-batches/{id}/match"),
            serde_json::json!({}),
        )
        .await
    }

    pub async fn import_conflicts(&self, id: &str) -> Result<Vec<ImportConflictDto>, String> {
        self.send(
            Method::GET,
            &format!("/api/import-batches/{id}/conflicts"),
            None,
            true,
        )
        .await
    }

    pub async fn confirm_import_match(
        &self,
        id: &str,
        row_id: &str,
        request: ConfirmImportMatchRequest,
    ) -> Result<ImportStagingRowDto, String> {
        self.write(
            Method::POST,
            &format!("/api/import-batches/{id}/rows/{row_id}/confirm"),
            request,
        )
        .await
    }

    pub async fn verify_import_batch(&self, id: &str) -> Result<ImportBatchReportDto, String> {
        self.write(
            Method::POST,
            &format!("/api/import-batches/{id}/verify"),
            serde_json::json!({}),
        )
        .await
    }

    pub async fn import_batch_report(&self, id: &str) -> Result<ImportBatchReportDto, String> {
        self.send(
            Method::GET,
            &format!("/api/import-batches/{id}/report"),
            None,
            true,
        )
        .await
    }

    pub async fn rollback_import_batch(
        &self,
        id: &str,
        reason: String,
    ) -> Result<ImportBatchDto, String> {
        self.write(
            Method::POST,
            &format!("/api/import-batches/{id}/rollback"),
            RollbackImportBatchRequest { reason },
        )
        .await
    }

    pub async fn attribute_definitions(
        &self,
        status: Option<&str>,
        industry_code: Option<&str>,
    ) -> Result<Page<AttributeDefinitionDto>, String> {
        let mut query = vec![("limit", "100".to_string()), ("offset", "0".to_string())];
        if let Some(value) = status.filter(|value| !value.trim().is_empty()) {
            query.push(("status", value.to_string()));
        }
        if let Some(value) = industry_code.filter(|value| !value.trim().is_empty()) {
            query.push(("industry_code", value.to_string()));
        }
        self.get_page("/api/attribute-definitions", &query).await
    }

    pub async fn create_attribute_definition(
        &self,
        request: CreateAttributeDefinitionRequest,
    ) -> Result<AttributeDefinitionDto, String> {
        self.write(Method::POST, "/api/attribute-definitions", request)
            .await
    }

    pub async fn update_attribute_definition(
        &self,
        id: &str,
        request: UpdateAttributeDefinitionRequest,
    ) -> Result<AttributeDefinitionDto, String> {
        self.write(
            Method::PUT,
            &format!("/api/attribute-definitions/{id}"),
            request,
        )
        .await
    }

    pub async fn goods_attribute_values(
        &self,
        goods_id: Uuid,
    ) -> Result<Vec<GoodsAttributeValueDto>, String> {
        self.send(
            Method::GET,
            &format!("/api/goods/{goods_id}/attributes"),
            None,
            true,
        )
        .await
    }

    pub async fn set_goods_attribute_value(
        &self,
        request: SetGoodsAttributeValueRequest,
    ) -> Result<GoodsAttributeValueDto, String> {
        let path = format!("/api/goods/{}/attributes", request.goods_id);
        self.write(Method::POST, &path, request).await
    }

    // ---- 价格表 ----

    pub async fn price_lists(
        &self,
        kind: Option<&str>,
        active: Option<bool>,
    ) -> Result<Page<PriceListDto>, String> {
        let mut query = vec![("limit", "100".to_string()), ("offset", "0".to_string())];
        if let Some(value) = kind.filter(|value| !value.trim().is_empty()) {
            query.push(("kind", value.to_string()));
        }
        if let Some(value) = active {
            query.push(("active", value.to_string()));
        }
        self.get_page("/api/price-lists", &query).await
    }

    pub async fn create_price_list(
        &self,
        request: CreatePriceListRequest,
    ) -> Result<PriceListDto, String> {
        self.write(Method::POST, "/api/price-lists", request).await
    }

    pub async fn update_price_list(
        &self,
        id: &str,
        request: UpdatePriceListRequest,
    ) -> Result<PriceListDto, String> {
        self.write(Method::PUT, &format!("/api/price-lists/{id}"), request)
            .await
    }

    pub async fn delete_price_list(&self, id: &str) -> Result<(), String> {
        self.send::<Value>(
            Method::DELETE,
            &format!("/api/price-lists/{id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    pub async fn price_list_items(&self, id: &str) -> Result<Vec<PriceListItemDto>, String> {
        self.send(
            Method::GET,
            &format!("/api/price-lists/{id}/items"),
            None,
            true,
        )
        .await
    }

    pub async fn add_price_list_item(
        &self,
        id: &str,
        request: AddPriceListItemRequest,
    ) -> Result<PriceListItemDto, String> {
        self.write(
            Method::POST,
            &format!("/api/price-lists/{id}/items"),
            request,
        )
        .await
    }

    pub async fn delete_price_list_item(&self, id: &str, item_id: &str) -> Result<(), String> {
        self.send::<Value>(
            Method::DELETE,
            &format!("/api/price-lists/{id}/items/{item_id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    pub async fn resolve_price(
        &self,
        request: ResolvePriceRequest,
    ) -> Result<ResolvePriceResponse, String> {
        self.write(Method::POST, "/api/price-lists/resolve", request)
            .await
    }

    // ---- BOM / 配方 ----

    pub async fn boms(
        &self,
        goods_id: Option<&str>,
        enabled: Option<bool>,
    ) -> Result<Page<BomDto>, String> {
        let mut query = vec![("limit", "100".to_string()), ("offset", "0".to_string())];
        if let Some(value) = goods_id.filter(|value| !value.trim().is_empty()) {
            query.push(("goods_id", value.to_string()));
        }
        if let Some(value) = enabled {
            query.push(("enabled", value.to_string()));
        }
        self.get_page("/api/boms", &query).await
    }

    pub async fn create_bom(&self, request: CreateBomRequest) -> Result<BomDto, String> {
        self.write(Method::POST, "/api/boms", request).await
    }

    pub async fn update_bom(&self, id: &str, request: UpdateBomRequest) -> Result<BomDto, String> {
        self.write(Method::PUT, &format!("/api/boms/{id}"), request)
            .await
    }

    pub async fn delete_bom(&self, id: &str) -> Result<(), String> {
        self.send::<Value>(Method::DELETE, &format!("/api/boms/{id}"), None, true)
            .await
            .map(|_| ())
    }

    pub async fn bom_items(&self, id: &str) -> Result<Vec<BomItemDto>, String> {
        self.send(Method::GET, &format!("/api/boms/{id}/items"), None, true)
            .await
    }

    pub async fn add_bom_item(
        &self,
        id: &str,
        request: AddBomItemRequest,
    ) -> Result<BomItemDto, String> {
        self.write(Method::POST, &format!("/api/boms/{id}/items"), request)
            .await
    }

    pub async fn delete_bom_item(&self, id: &str, item_id: &str) -> Result<(), String> {
        self.send::<Value>(
            Method::DELETE,
            &format!("/api/boms/{id}/items/{item_id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    // ---- 序列号 ----

    pub async fn serial_numbers(
        &self,
        sku_id: Option<&str>,
        warehouse_id: Option<&str>,
        status: Option<&str>,
    ) -> Result<Page<SerialNumberDto>, String> {
        let mut query = vec![("limit", "100".to_string()), ("offset", "0".to_string())];
        for (key, value) in [
            ("sku_id", sku_id),
            ("warehouse_id", warehouse_id),
            ("status", status),
        ] {
            if let Some(value) = value.filter(|value| !value.trim().is_empty()) {
                query.push((key, value.to_string()));
            }
        }
        self.get_page("/api/serial-numbers", &query).await
    }

    pub async fn register_serial_numbers(
        &self,
        request: RegisterSerialNumbersRequest,
    ) -> Result<Vec<SerialNumberDto>, String> {
        self.write(Method::POST, "/api/serial-numbers", request)
            .await
    }

    pub async fn issue_serial_numbers(
        &self,
        request: IssueSerialNumbersRequest,
    ) -> Result<Vec<SerialNumberDto>, String> {
        self.write(Method::POST, "/api/serial-numbers/issue", request)
            .await
    }

    pub async fn return_serial_numbers(
        &self,
        request: ReturnSerialNumbersRequest,
    ) -> Result<Vec<SerialNumberDto>, String> {
        self.write(Method::POST, "/api/serial-numbers/return", request)
            .await
    }

    pub async fn food_extension_state(&self) -> Result<FoodExtensionStateDto, String> {
        self.send(Method::GET, "/api/foundation/food-extension", None, true)
            .await
    }

    pub async fn save_food_product_profile(
        &self,
        product_id: Uuid,
        request: SaveFoodProductProfileRequest,
    ) -> Result<FoodProductProfileDto, String> {
        self.write(
            Method::PUT,
            &format!("/api/foundation/food-extension/products/{product_id}"),
            request,
        )
        .await
    }

    pub async fn opening_initialization(&self) -> Result<Option<OpeningInitializationDto>, String> {
        self.send(Method::GET, "/api/opening-initialization", None, true)
            .await
    }

    pub async fn initialize_opening(
        &self,
        request: InitializeOpeningRequest,
    ) -> Result<OpeningInitializationDto, String> {
        self.write(Method::POST, "/api/opening-initialization", request)
            .await
    }

    pub async fn product_units(&self, product_id: Uuid) -> Result<Vec<ProductUnitDto>, String> {
        self.send(
            Method::GET,
            &format!("/api/products/{product_id}/units"),
            None,
            true,
        )
        .await
    }

    pub async fn create_product_unit(
        &self,
        product_id: Uuid,
        request: CreateProductUnitRequest,
    ) -> Result<ProductUnitDto, String> {
        self.write(
            Method::POST,
            &format!("/api/products/{product_id}/units"),
            request,
        )
        .await
    }

    pub async fn update_product_unit(
        &self,
        product_id: Uuid,
        unit_id: Uuid,
        request: UpdateProductUnitRequest,
    ) -> Result<ProductUnitDto, String> {
        self.write(
            Method::PUT,
            &format!("/api/products/{product_id}/units/{unit_id}"),
            request,
        )
        .await
    }

    pub async fn product_barcodes(
        &self,
        product_id: Uuid,
    ) -> Result<Vec<ProductBarcodeDto>, String> {
        self.send(
            Method::GET,
            &format!("/api/products/{product_id}/barcodes"),
            None,
            true,
        )
        .await
    }

    pub async fn create_product_barcode(
        &self,
        product_id: Uuid,
        request: CreateProductBarcodeRequest,
    ) -> Result<ProductBarcodeDto, String> {
        self.write(
            Method::POST,
            &format!("/api/products/{product_id}/barcodes"),
            request,
        )
        .await
    }

    pub async fn update_product_barcode(
        &self,
        product_id: Uuid,
        barcode_id: Uuid,
        request: UpdateProductBarcodeRequest,
    ) -> Result<ProductBarcodeDto, String> {
        self.write(
            Method::PUT,
            &format!("/api/products/{product_id}/barcodes/{barcode_id}"),
            request,
        )
        .await
    }

    pub async fn delete_product_barcode(
        &self,
        product_id: Uuid,
        barcode_id: Uuid,
    ) -> Result<(), String> {
        self.send::<Value>(
            Method::DELETE,
            &format!("/api/products/{product_id}/barcodes/{barcode_id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    #[allow(dead_code)]
    pub async fn resolve_product_by_barcode(&self, code: &str) -> Result<ProductDto, String> {
        self.send(
            Method::GET,
            &format!("/api/barcodes/resolve?code={code}"),
            None,
            true,
        )
        .await
    }

    #[allow(dead_code)]
    pub async fn export_product_barcodes(&self) -> Result<Vec<ProductBarcodeExportRow>, String> {
        self.send(Method::GET, "/api/product-barcodes/export", None, true)
            .await
    }

    #[allow(dead_code)]
    pub async fn import_product_barcodes(
        &self,
        request: ProductBarcodeImportRequest,
    ) -> Result<ProductBarcodeImportReport, String> {
        self.write(Method::POST, "/api/product-barcodes/import", request)
            .await
    }

    pub async fn set_display_alias(
        &self,
        owner: &str,
        id: Uuid,
        request: DisplayAliasRequest,
    ) -> Result<Option<AliasDto>, String> {
        self.write(
            Method::PUT,
            &format!("/api/{owner}/{id}/display-alias"),
            request,
        )
        .await
    }

    pub async fn aliases_for_goods(
        &self,
        owner: &str,
        id: Uuid,
        goods_id: Option<Uuid>,
    ) -> Result<Page<AliasDto>, String> {
        let mut query = vec![("limit", "100".into()), ("offset", "0".into())];
        if let Some(goods_id) = goods_id {
            query.push(("goods_id", goods_id.to_string()));
        }
        self.get_page(&format!("/api/{owner}/{id}/aliases"), &query)
            .await
    }

    pub async fn create_alias(
        &self,
        owner: &str,
        id: Uuid,
        request: CreateAliasRequest,
    ) -> Result<AliasDto, String> {
        self.write(Method::POST, &format!("/api/{owner}/{id}/aliases"), request)
            .await
    }

    pub async fn update_alias(
        &self,
        owner: &str,
        id: Uuid,
        alias_id: Uuid,
        request: UpdateAliasRequest,
    ) -> Result<AliasDto, String> {
        self.write(
            Method::PUT,
            &format!("/api/{owner}/{id}/aliases/{alias_id}"),
            request,
        )
        .await
    }

    pub async fn delete_alias(&self, owner: &str, id: Uuid, alias_id: Uuid) -> Result<(), String> {
        self.send::<Value>(
            Method::DELETE,
            &format!("/api/{owner}/{id}/aliases/{alias_id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    pub async fn product_partner_links(
        &self,
        product_id: Uuid,
        role: Option<&str>,
    ) -> Result<Page<ProductPartnerLinkDto>, String> {
        let mut query = vec![
            ("product_id", product_id.to_string()),
            ("limit", "100".into()),
            ("offset", "0".into()),
        ];
        if let Some(role) = role {
            query.push(("role", role.to_string()));
        }
        self.get_page("/api/product-partner-links", &query).await
    }

    pub async fn create_product_partner_link(
        &self,
        request: CreateProductPartnerLinkRequest,
    ) -> Result<ProductPartnerLinkDto, String> {
        self.write(Method::POST, "/api/product-partner-links", request)
            .await
    }

    pub async fn update_product_partner_link(
        &self,
        id: Uuid,
        request: UpdateProductPartnerLinkRequest,
    ) -> Result<ProductPartnerLinkDto, String> {
        self.write(
            Method::PUT,
            &format!("/api/product-partner-links/{id}"),
            request,
        )
        .await
    }

    pub async fn delete_product_partner_link(&self, id: Uuid) -> Result<(), String> {
        self.send::<Value>(
            Method::DELETE,
            &format!("/api/product-partner-links/{id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    pub async fn purchase_orders_page(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Page<PurchaseOrderDto>, String> {
        self.list_page("/api/purchase-orders", "", limit, offset)
            .await
    }

    pub async fn purchase_order(&self, id: Uuid) -> Result<PurchaseOrderDto, String> {
        self.send(
            Method::GET,
            &format!("/api/purchase-orders/{id}"),
            None,
            true,
        )
        .await
    }

    pub async fn create_purchase_order(
        &self,
        request: CreatePurchaseOrderRequest,
    ) -> Result<PurchaseOrderDto, String> {
        self.write(Method::POST, "/api/purchase-orders", request)
            .await
    }

    pub async fn purchase_action(
        &self,
        id: Uuid,
        action: &str,
        body: Option<Value>,
    ) -> Result<PurchaseOrderDto, String> {
        self.write(
            Method::POST,
            &format!("/api/purchase-orders/{id}/{action}"),
            body.unwrap_or_else(|| json!({})),
        )
        .await
    }

    pub async fn sales_orders_page(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Page<SalesOrderDto>, String> {
        self.list_page("/api/sales-orders", "", limit, offset).await
    }

    pub async fn sales_order(&self, id: Uuid) -> Result<SalesOrderDto, String> {
        self.send(Method::GET, &format!("/api/sales-orders/{id}"), None, true)
            .await
    }

    pub async fn create_sales_order(
        &self,
        request: CreateSalesOrderRequest,
    ) -> Result<SalesOrderDto, String> {
        self.write(Method::POST, "/api/sales-orders", request).await
    }

    pub async fn sales_action(
        &self,
        id: Uuid,
        action: &str,
        body: Option<Value>,
    ) -> Result<SalesOrderDto, String> {
        self.write(
            Method::POST,
            &format!("/api/sales-orders/{id}/{action}"),
            body.unwrap_or_else(|| json!({})),
        )
        .await
    }

    /// v2 库存台账余额：单据执行写入 stocks，旧汇总表不会同步，因此页面改读此端点。
    /// 端点只返回当前页数组，额外探测下一页以驱动分页控件。
    pub async fn stock_balances_v2_page(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<StockBalanceV2Dto>, i64), String> {
        let items: Vec<StockBalanceV2Dto> = self
            .send(
                Method::GET,
                &format!("/api/v2/stocks?limit={limit}&offset={offset}"),
                None,
                true,
            )
            .await?;
        let mut total = offset + items.len() as i64;
        if items.len() as i64 == limit {
            let next: Vec<StockBalanceV2Dto> = self
                .send(
                    Method::GET,
                    &format!("/api/v2/stocks?limit=1&offset={}", offset + limit),
                    None,
                    true,
                )
                .await?;
            if !next.is_empty() {
                total += 1;
            }
        }
        Ok((items, total))
    }

    pub async fn cost_layers(
        &self,
        warehouse_id: Uuid,
        sku_id: Uuid,
    ) -> Result<Vec<CostLayerDto>, String> {
        self.send(
            Method::GET,
            &format!("/api/v2/cost-layers?warehouse_id={warehouse_id}&sku_id={sku_id}"),
            None,
            true,
        )
        .await
    }

    pub async fn movements_page(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Page<StockMovementDto>, String> {
        self.list_page("/api/inventory/movements", "", limit, offset)
            .await
    }

    pub async fn adjust_stock(
        &self,
        request: AdjustStockRequest,
    ) -> Result<StockBalanceDto, String> {
        self.write(Method::POST, "/api/inventory/adjustments", request)
            .await
    }

    // ============ 统一库存单据 ============

    pub async fn stock_bills_page(
        &self,
        filters: &[(&str, String)],
        limit: i64,
        offset: i64,
    ) -> Result<Page<StockBillListItemDto>, String> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        query.extend_from_slice(filters);
        self.get_page("/api/stock-bills", &query).await
    }

    pub async fn stock_bill(&self, id: Uuid) -> Result<StockBillDto, String> {
        self.send(Method::GET, &format!("/api/stock-bills/{id}"), None, true)
            .await
    }

    pub async fn create_stock_bill(
        &self,
        request: CreateStockBillRequest,
    ) -> Result<StockBillDto, String> {
        self.write(Method::POST, "/api/stock-bills", request).await
    }

    pub async fn stock_bill_action(
        &self,
        id: Uuid,
        action: &str,
        body: Option<Value>,
    ) -> Result<StockBillDto, String> {
        self.write(
            Method::POST,
            &format!("/api/stock-bills/{id}/{action}"),
            body.unwrap_or_else(|| json!({})),
        )
        .await
    }

    pub async fn receive_transit(
        &self,
        id: Uuid,
        request: ReceiveTransitRequest,
    ) -> Result<StockBillDto, String> {
        self.write(
            Method::POST,
            &format!("/api/stock-bills/{id}/receive-transit"),
            request,
        )
        .await
    }

    pub async fn recount_stock_bill(&self, id: Uuid) -> Result<RecountStockBillResponse, String> {
        self.write(
            Method::POST,
            &format!("/api/stock-bills/{id}/recount"),
            json!({}),
        )
        .await
    }

    pub async fn count_policy(&self) -> Result<CountPolicyDto, String> {
        self.send(Method::GET, "/api/stock-bills/count-policy", None, true)
            .await
    }

    pub async fn goods(&self) -> Result<Vec<GoodsDto>, String> {
        self.send(Method::GET, "/api/v2/goods", None, true).await
    }

    pub async fn goods_detail(&self, id: Uuid) -> Result<GoodsDto, String> {
        self.send(Method::GET, &format!("/api/v2/goods/{id}"), None, true)
            .await
    }

    pub async fn goods_page(
        &self,
        keyword: &str,
        active: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<GoodsDto>, String> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        add_search_query(&mut query, keyword);
        if let Some(active) = active {
            query.push(("active", active.to_string()));
        }
        self.get_page("/api/v2/goods/search", &query).await
    }

    pub async fn master_data_audit_page(
        &self,
        target_type: Option<&str>,
        target_id: Option<Uuid>,
        operator_user_id: Option<Uuid>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<MasterDataAuditLogDto>, String> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        if let Some(value) = target_type.filter(|value| !value.is_empty()) {
            query.push(("target_type", value.to_string()));
        }
        if let Some(value) = target_id {
            query.push(("target_id", value.to_string()));
        }
        if let Some(value) = operator_user_id {
            query.push(("operator_user_id", value.to_string()));
        }
        self.get_page("/api/v2/master-data-audits", &query).await
    }

    pub async fn create_goods(&self, request: CreateGoodsRequest) -> Result<GoodsDto, String> {
        self.write(Method::POST, "/api/v2/goods", request).await
    }

    pub async fn create_goods_with_default_sku(
        &self,
        request: CreateGoodsWithDefaultSkuRequest,
    ) -> Result<GoodsWithDefaultSkuDto, String> {
        self.write(Method::POST, "/api/v2/goods/with-default-sku", request)
            .await
    }

    pub async fn update_goods(
        &self,
        id: Uuid,
        request: UpdateGoodsRequest,
    ) -> Result<GoodsDto, String> {
        self.write(Method::PUT, &format!("/api/v2/goods/{id}"), request)
            .await
    }

    pub async fn goods_deactivation_impact(
        &self,
        id: Uuid,
    ) -> Result<DeactivationImpactDto, String> {
        self.send(
            Method::GET,
            &format!("/api/v2/goods/{id}/deactivation-impact"),
            None,
            true,
        )
        .await
    }

    pub async fn goods_merge_impact(
        &self,
        source: Uuid,
        target: Uuid,
    ) -> Result<GoodsMergeImpactDto, String> {
        self.send(
            Method::GET,
            &format!("/api/v2/goods/{source}/merge-impact?target_id={target}"),
            None,
            true,
        )
        .await
    }

    pub async fn merge_goods(
        &self,
        source: Uuid,
        target: Uuid,
    ) -> Result<GoodsMergeResultDto, String> {
        self.write(
            Method::POST,
            &format!("/api/v2/goods/{source}/merge"),
            GoodsMergeRequest {
                target_goods_id: target,
            },
        )
        .await
    }

    pub async fn scan_sku(&self, request: SkuScanRequest) -> Result<SkuScanResultDto, String> {
        self.write(Method::POST, "/api/v2/skus/scan", request).await
    }

    pub async fn external_mappings(
        &self,
        entity_type: Option<&str>,
        source_system: Option<&str>,
        target_id: Option<Uuid>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<ExternalMappingDto>, String> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        if let Some(value) = entity_type.filter(|value| !value.is_empty()) {
            query.push(("entity_type", value.to_string()));
        }
        if let Some(value) = source_system.filter(|value| !value.trim().is_empty()) {
            query.push(("source_system", value.trim().to_string()));
        }
        if let Some(value) = target_id {
            query.push(("target_id", value.to_string()));
        }
        self.get_page("/api/v2/external-mappings", &query).await
    }

    pub async fn bind_external_mapping(
        &self,
        request: BindExternalMappingRequest,
    ) -> Result<ExternalMappingDto, String> {
        self.write(Method::POST, "/api/v2/external-mappings", request)
            .await
    }

    pub async fn unbind_external_mapping(&self, id: Uuid) -> Result<(), String> {
        self.send::<UnbindExternalMappingResponse>(
            Method::DELETE,
            &format!("/api/v2/external-mappings/{id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    pub async fn skus(&self) -> Result<Vec<SkuDto>, String> {
        self.send(Method::GET, "/api/v2/skus", None, true).await
    }

    pub async fn skus_for_goods(&self, goods_id: Uuid) -> Result<Vec<SkuDto>, String> {
        self.send(
            Method::GET,
            &format!("/api/v2/skus?goods_id={goods_id}"),
            None,
            true,
        )
        .await
    }

    pub async fn create_sku(&self, request: CreateSkuRequest) -> Result<SkuDto, String> {
        self.write(Method::POST, "/api/v2/skus", request).await
    }

    pub async fn sku_legacy_product(&self, id: Uuid) -> Result<SkuLegacyProductDto, String> {
        self.send(
            Method::GET,
            &format!("/api/v2/skus/{id}/legacy-product"),
            None,
            true,
        )
        .await
    }

    pub async fn ensure_sku_legacy_product(&self, id: Uuid) -> Result<SkuLegacyProductDto, String> {
        self.write(
            Method::POST,
            &format!("/api/v2/skus/{id}/legacy-product/ensure"),
            json!({}),
        )
        .await
    }

    pub async fn sku_detail(&self, id: Uuid) -> Result<SkuDto, String> {
        self.send(Method::GET, &format!("/api/v2/skus/{id}"), None, true)
            .await
    }

    pub async fn update_sku(&self, id: Uuid, request: UpdateSkuRequest) -> Result<SkuDto, String> {
        self.write(Method::PUT, &format!("/api/v2/skus/{id}"), request)
            .await
    }

    pub async fn sku_deactivation_impact(&self, id: Uuid) -> Result<DeactivationImpactDto, String> {
        self.send(
            Method::GET,
            &format!("/api/v2/skus/{id}/deactivation-impact"),
            None,
            true,
        )
        .await
    }

    pub async fn units(&self) -> Result<Vec<UnitDto>, String> {
        self.send(Method::GET, "/api/v2/units", None, true).await
    }

    pub async fn product_sku_bindings(&self) -> Result<Vec<ProductSkuBindingDto>, String> {
        self.send(Method::GET, "/api/v2/product-sku-bindings", None, true)
            .await
    }

    pub async fn bind_product_sku(
        &self,
        request: BindProductSkuRequest,
    ) -> Result<ProductSkuBindingDto, String> {
        self.write(Method::POST, "/api/v2/product-sku-bindings", request)
            .await
    }

    pub async fn ensure_default_product_sku(
        &self,
        product_id: Uuid,
    ) -> Result<ProductSkuBindingDto, String> {
        self.write(
            Method::POST,
            "/api/v2/product-sku-bindings/ensure-default",
            EnsureDefaultProductSkuRequest { product_id },
        )
        .await
    }

    pub async fn scale_devices(&self) -> Result<Vec<ScaleDeviceDto>, String> {
        self.send(Method::GET, "/api/scale-devices", None, true)
            .await
    }

    pub async fn create_scale_device(
        &self,
        request: CreateScaleDeviceRequest,
    ) -> Result<ScaleDeviceDto, String> {
        self.write(Method::POST, "/api/scale-devices", request)
            .await
    }

    pub async fn update_scale_device(
        &self,
        id: Uuid,
        request: UpdateScaleDeviceRequest,
    ) -> Result<ScaleDeviceDto, String> {
        self.write(Method::PUT, &format!("/api/scale-devices/{id}"), request)
            .await
    }

    pub async fn delete_scale_device(&self, id: Uuid) -> Result<(), String> {
        self.send::<Value>(
            Method::DELETE,
            &format!("/api/scale-devices/{id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    #[allow(dead_code)]
    pub async fn product_scale_codes(
        &self,
        product_id: Uuid,
    ) -> Result<Vec<ProductScaleCodeDto>, String> {
        self.send(
            Method::GET,
            &format!("/api/products/{product_id}/scale-codes"),
            None,
            true,
        )
        .await
    }

    #[allow(dead_code)]
    pub async fn create_product_scale_code(
        &self,
        product_id: Uuid,
        request: CreateProductScaleCodeRequest,
    ) -> Result<ProductScaleCodeDto, String> {
        self.write(
            Method::POST,
            &format!("/api/products/{product_id}/scale-codes"),
            request,
        )
        .await
    }

    #[allow(dead_code)]
    pub async fn update_product_scale_code(
        &self,
        product_id: Uuid,
        code_id: Uuid,
        request: UpdateProductScaleCodeRequest,
    ) -> Result<ProductScaleCodeDto, String> {
        self.write(
            Method::PUT,
            &format!("/api/products/{product_id}/scale-codes/{code_id}"),
            request,
        )
        .await
    }

    #[allow(dead_code)]
    pub async fn delete_product_scale_code(
        &self,
        product_id: Uuid,
        code_id: Uuid,
    ) -> Result<(), String> {
        self.send::<Value>(
            Method::DELETE,
            &format!("/api/products/{product_id}/scale-codes/{code_id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    pub async fn sku_scale_codes(&self, sku_id: Uuid) -> Result<Vec<ProductScaleCodeDto>, String> {
        self.send(
            Method::GET,
            &format!("/api/v2/skus/{sku_id}/scale-codes"),
            None,
            true,
        )
        .await
    }

    pub async fn create_sku_scale_code(
        &self,
        sku_id: Uuid,
        request: CreateProductScaleCodeRequest,
    ) -> Result<ProductScaleCodeDto, String> {
        self.write(
            Method::POST,
            &format!("/api/v2/skus/{sku_id}/scale-codes"),
            request,
        )
        .await
    }

    pub async fn update_sku_scale_code(
        &self,
        sku_id: Uuid,
        code_id: Uuid,
        request: UpdateProductScaleCodeRequest,
    ) -> Result<ProductScaleCodeDto, String> {
        self.write(
            Method::PUT,
            &format!("/api/v2/skus/{sku_id}/scale-codes/{code_id}"),
            request,
        )
        .await
    }

    pub async fn delete_sku_scale_code(&self, sku_id: Uuid, code_id: Uuid) -> Result<(), String> {
        self.send::<Value>(
            Method::DELETE,
            &format!("/api/v2/skus/{sku_id}/scale-codes/{code_id}"),
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    pub async fn reconcile_stocks(
        &self,
        warehouse_id: Option<Uuid>,
    ) -> Result<StockReconciliationReportDto, String> {
        let path = match warehouse_id {
            Some(id) => format!("/api/v2/stocks/reconciliation?warehouse_id={id}"),
            None => "/api/v2/stocks/reconciliation".into(),
        };
        self.send(Method::GET, &path, None, true).await
    }

    pub async fn expiring_stocks(&self, days: i64) -> Result<Vec<ExpiringStockV2Dto>, String> {
        self.send(
            Method::GET,
            &format!("/api/v2/stocks/expiring?days={days}&limit=200"),
            None,
            true,
        )
        .await
    }

    pub async fn expiry_alerts(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<ExpiryAlertDto>, String> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        if let Some(status) = status {
            query.push(("status", status.to_string()));
        }
        self.get_page("/api/v2/expiry-alerts", &query).await
    }

    pub async fn expiry_alert_summary(&self) -> Result<ExpiryAlertSummaryDto, String> {
        self.send(Method::GET, "/api/v2/expiry-alerts/summary", None, true)
            .await
    }

    pub async fn mark_expiry_alert_read(&self, id: Uuid) -> Result<(), String> {
        self.send::<Value>(
            Method::POST,
            &format!("/api/v2/expiry-alerts/{id}/read"),
            Some(json!({})),
            false,
        )
        .await
        .map(|_| ())
    }

    pub async fn mark_all_expiry_alerts_read(&self) -> Result<u64, String> {
        self.send(
            Method::POST,
            "/api/v2/expiry-alerts/read-all",
            Some(json!({})),
            false,
        )
        .await
    }

    pub async fn handle_expiry_alert(
        &self,
        id: Uuid,
        remark: String,
    ) -> Result<ExpiryAlertDto, String> {
        self.write(
            Method::POST,
            &format!("/api/v2/expiry-alerts/{id}/handle"),
            HandleExpiryAlertRequest { remark },
        )
        .await
    }

    pub async fn scan_expiry_alerts(&self) -> Result<u64, String> {
        let result: ExpiryScanResultDto = self
            .write(Method::POST, "/api/v2/expiry-alerts/scan", json!({}))
            .await?;
        Ok(result.events)
    }

    pub async fn expiry_webhook_config(&self) -> Result<ExpiryWebhookConfigDto, String> {
        self.send(
            Method::GET,
            "/api/v2/expiry-alerts/webhook-config",
            None,
            true,
        )
        .await
    }

    pub async fn save_expiry_webhook_config(
        &self,
        request: SaveExpiryWebhookConfigRequest,
    ) -> Result<ExpiryWebhookConfigDto, String> {
        self.write(Method::PUT, "/api/v2/expiry-alerts/webhook-config", request)
            .await
    }

    pub async fn expired_release_audits(
        &self,
        warehouse_id: Option<Uuid>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<ExpiredReleaseAuditDto>, String> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        if let Some(id) = warehouse_id {
            query.push(("warehouse_id", id.to_string()));
        }
        self.get_page("/api/v2/stocks/expired-release-audits", &query)
            .await
    }

    async fn get_page<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Page<T>, String> {
        let request = self.client.get(api_url(path)).query(query);
        let response = with_timeout(request.send()).await?.map_err(map_transport)?;
        with_timeout(Self::decode(response)).await?
    }

    async fn list_page<T: DeserializeOwned>(
        &self,
        path: &str,
        keyword: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Page<T>, String> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        add_search_query(&mut query, keyword);
        self.get_page(path, &query).await
    }

    async fn write<T: DeserializeOwned, B: serde::Serialize>(
        &self,
        method: Method,
        path: &str,
        body: B,
    ) -> Result<T, String> {
        self.send(
            method,
            path,
            Some(serde_json::to_value(body).map_err(map_transport)?),
            true,
        )
        .await
    }

    async fn send<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        idempotent: bool,
    ) -> Result<T, String> {
        let mut request = self.client.request(method, api_url(path));
        if let Some(body) = body {
            request = request.json(&body);
        }
        if idempotent && !path.ends_with("/auth/logout") {
            request = request.header("Idempotency-Key", Uuid::new_v4().simple().to_string());
        }
        let response = with_timeout(request.send()).await?.map_err(map_transport)?;
        with_timeout(Self::decode(response)).await?
    }

    async fn decode<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, String> {
        let status = response.status();
        let text = response.text().await.map_err(map_transport)?;
        if !status.is_success() {
            if let Ok(error) = serde_json::from_str::<ApiError>(&text) {
                return Err(error.message);
            }
            return Err(match status {
                StatusCode::UNAUTHORIZED => "登录状态无效或已过期".into(),
                StatusCode::FORBIDDEN => "当前角色无权执行该操作".into(),
                StatusCode::REQUEST_TIMEOUT => "请求超时，请稍后重试".into(),
                _ => format!("请求失败（HTTP {}）", status.as_u16()),
            });
        }
        decode_success_envelope::<T>(&text)
    }
}

fn add_search_query(query: &mut Vec<(&str, String)>, keyword: &str) {
    if !keyword.trim().is_empty() {
        query.push(("keyword", keyword.trim().to_string()));
    }
}

/// 构造单据 CSV 导出的同源相对地址；仅接受安全字符的筛选值，
/// 浏览器以当前会话 Cookie 直接下载。
pub fn stock_bills_export_url(filters: &[(&str, String)]) -> String {
    let safe = |value: &str| {
        !value.is_empty()
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
    };
    let mut query: Vec<String> = Vec::new();
    for (key, value) in filters {
        if safe(value) {
            query.push(format!("{key}={value}"));
        }
    }
    if query.is_empty() {
        format!("{API_BASE}/api/stock-bills/export")
    } else {
        format!("{API_BASE}/api/stock-bills/export?{}", query.join("&"))
    }
}

fn api_url(path: &str) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let origin = web_sys::window()
            .expect("browser window is unavailable")
            .location()
            .origin()
            .expect("browser origin is unavailable");
        format!("{origin}{API_BASE}{path}")
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        format!("{API_BASE}{path}")
    }
}

#[cfg(target_arch = "wasm32")]
async fn with_timeout<F: Future>(future: F) -> Result<F::Output, String> {
    match select(pin!(future), pin!(sleep(API_TIMEOUT))).await {
        Either::Left((output, _)) => Ok(output),
        Either::Right(((), _)) => Err("请求超时（15 秒）".into()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn with_timeout<F: Future>(future: F) -> Result<F::Output, String> {
    // 原生 Reqwest Client 的 timeout 同时覆盖请求发送和响应体读取。
    Ok(future.await)
}

fn decode_success_envelope<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str::<ApiResponse<T>>(text)
        .map(|response| response.data)
        .map_err(|error| format!("响应格式错误：{error}"))
}

fn map_transport(error: impl std::fmt::Display) -> String {
    format!("无法连接服务器：{error}")
}

#[cfg(test)]
mod response_decoding_tests {
    use super::*;

    #[test]
    fn api_envelope_unwraps_price_strategy_collection_once() {
        let values = decode_success_envelope::<Vec<PriceStrategyDto>>(r#"{"data":[]}"#).unwrap();
        assert!(values.is_empty());
        assert!(decode_success_envelope::<Vec<PriceStrategyDto>>("").is_err());
    }

    #[test]
    fn legacy_product_envelope_unwraps_single_dto_once() {
        let value = decode_success_envelope::<SkuLegacyProductDto>(
            r#"{"data":{"sku_id":"00000000-0000-0000-0000-000000000001","product_id":null,"product_code":null,"product_name":null,"bound":false}}"#,
        )
        .unwrap();
        assert!(!value.bound);
    }
}
