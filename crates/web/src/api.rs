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
        self.list_page("/api/products", keyword, limit, offset)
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

    pub async fn warehouses(&self, keyword: &str) -> Result<Page<WarehouseDto>, String> {
        self.warehouses_page(keyword, 100, 0).await
    }

    pub async fn warehouses_page(
        &self,
        keyword: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Page<WarehouseDto>, String> {
        self.list_page("/api/warehouses", keyword, limit, offset)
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

    pub async fn partners(&self, keyword: &str) -> Result<Page<PartnerDto>, String> {
        self.partners_page(keyword, 100, 0).await
    }

    pub async fn partners_page(
        &self,
        keyword: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Page<PartnerDto>, String> {
        self.list_page("/api/partners", keyword, limit, offset)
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

    pub async fn balances_page(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Page<StockBalanceDto>, String> {
        self.list_page("/api/inventory/balances", "", limit, offset)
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

    async fn list_page<T: DeserializeOwned>(
        &self,
        path: &str,
        keyword: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Page<T>, String> {
        let mut request = self
            .client
            .get(api_url(path))
            .query(&[("limit", limit), ("offset", offset)]);
        if !keyword.trim().is_empty() {
            request = request.query(&[("keyword", keyword.trim())]);
        }
        let response = with_timeout(request.send()).await?.map_err(map_transport)?;
        with_timeout(Self::decode(response)).await?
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
        serde_json::from_str::<ApiResponse<T>>(&text)
            .map(|response| response.data)
            .map_err(|error| format!("响应格式错误：{error}"))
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

fn map_transport(error: impl std::fmt::Display) -> String {
    format!("无法连接服务器：{error}")
}
