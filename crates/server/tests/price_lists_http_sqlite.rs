#![cfg(feature = "sqlite")]

use std::{
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::Duration,
};

use jxc_contracts::{
    ApiResponse, GoodsDto, LoginRequest, LoginResponse, Page, PriceListDto, PriceListItemDto,
    ProductDto, ProductSkuBindingDto, SalesOrderDto, SkuDto,
};
use reqwest::{
    Method, StatusCode,
    blocking::{Client, Response},
    cookie::Jar,
};
use rust_decimal::Decimal;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

struct ServerProcess {
    child: Child,
    database: PathBuf,
}

impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.database);
        let _ = std::fs::remove_file(format!("{}-shm", self.database.display()));
        let _ = std::fs::remove_file(format!("{}-wal", self.database.display()));
    }
}

struct TestServer {
    base: String,
    #[allow(dead_code)]
    process: ServerProcess,
}

impl TestServer {
    fn start() -> Self {
        let port = free_port();
        let database =
            std::env::temp_dir().join(format!("jxc-price-lists-http-{}.db", Uuid::now_v7()));
        let child = Command::new(env!("CARGO_BIN_EXE_jxc-server"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env("JXC_PROFILE", "windows-single")
            .env("SQLITE_PATH", &database)
            .env("WEB_MODE", "external")
            .env("JXC_TEST_ALLOW_EXTERNAL_WEB", "1")
            .env("HOST", "127.0.0.1")
            .env("PORT", port.to_string())
            .env("RUN_MIGRATIONS", "true")
            .env("COOKIE_SECURE", "false")
            .env("RATE_LIMIT_MODE", "local")
            .env("BOOTSTRAP_ADMIN_USERNAME", "admin")
            .env("BOOTSTRAP_ADMIN_PASSWORD", "test-admin-password")
            .env("RUST_LOG", "error")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut process = ServerProcess { child, database };
        let base = format!("http://127.0.0.1:{port}");
        let health = Client::builder()
            .timeout(Duration::from_millis(500))
            .build()
            .unwrap();
        for _ in 0..100 {
            assert!(
                process.child.try_wait().unwrap().is_none(),
                "SQLite 测试服务启动失败"
            );
            if health
                .get(format!("{base}/health/ready"))
                .send()
                .is_ok_and(|response| response.status().is_success())
            {
                return Self { base, process };
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("SQLite 测试服务在 10 秒内未就绪");
    }

    fn client(&self) -> Client {
        let jar = Arc::new(Jar::default());
        Client::builder()
            .cookie_provider(jar)
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap()
    }

    fn login(&self, client: &Client) -> LoginResponse {
        decode(
            client
                .post(format!("{}/api/auth/login", self.base))
                .json(&LoginRequest {
                    username: "admin".into(),
                    password: "test-admin-password".into(),
                })
                .send()
                .unwrap(),
        )
    }

    fn write_response(
        &self,
        client: &Client,
        method: Method,
        path: &str,
        key: &str,
        body: Value,
    ) -> Response {
        client
            .request(method, format!("{}{path}", self.base))
            .header("Idempotency-Key", key)
            .json(&body)
            .send()
            .unwrap()
    }

    fn write<T: DeserializeOwned>(
        &self,
        client: &Client,
        method: Method,
        path: &str,
        key: &str,
        body: Value,
    ) -> T {
        decode(self.write_response(client, method, path, key, body))
    }

    fn get<T: DeserializeOwned>(&self, client: &Client, path: &str) -> T {
        decode(client.get(format!("{}{path}", self.base)).send().unwrap())
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn decode<T: DeserializeOwned>(response: Response) -> T {
    let status = response.status();
    let text = response.text().unwrap();
    assert!(status.is_success(), "HTTP {status}: {text}");
    serde_json::from_str::<ApiResponse<T>>(&text)
        .unwrap_or_else(|error| panic!("响应格式错误: {error}: {text}"))
        .data
}

fn decimal(value: &str) -> Decimal {
    value.parse().unwrap()
}

#[test]
fn price_list_http_resolves_and_snapshots_sales_order_prices() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin);

    let customer: jxc_contracts::PartnerDto = server.write(
        &admin,
        Method::POST,
        "/api/partners",
        "price-list-customer",
        json!({
            "kind": "customer",
            "code": "PL-CUSTOMER",
            "name": "价格表客户",
            "contact_name": null,
            "phone": null
        }),
    );
    let warehouse: jxc_contracts::WarehouseDto = server.write(
        &admin,
        Method::POST,
        "/api/warehouses",
        "price-list-warehouse",
        json!({ "code": "PL-WH", "name": "价格表仓库" }),
    );
    let goods: GoodsDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/goods",
        "price-list-goods",
        json!({ "goods_code": "G-PL-HTTP", "name": "价格表测试商品", "base_unit_name": "个" }),
    );
    let sku: SkuDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/skus",
        "price-list-sku",
        json!({
            "goods_id": goods.id,
            "sku_code": "SKU-PL-HTTP",
            "unit_name": "个",
            "conversion_rate": "1"
        }),
    );
    let product: ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "price-list-product",
        json!({ "sku": "P-PL-HTTP", "name": "价格表旧流程商品", "unit": "个" }),
    );
    server.write::<ProductSkuBindingDto>(
        &admin,
        Method::POST,
        "/api/v2/product-sku-bindings",
        "price-list-binding",
        json!({ "product_id": product.id, "sku_id": sku.id }),
    );

    let today = chrono::Utc::now().date_naive().to_string();
    let list: PriceListDto = server.write(
        &admin,
        Method::POST,
        "/api/price-lists",
        "price-list-create",
        json!({
            "code": "PL-SALES-HTTP",
            "name": "销售价格表",
            "kind": "sales",
            "partner_id": customer.id.to_string(),
            "partner_role": "customer",
            "channel": null,
            "priority": 10,
            "effective_from": today,
            "effective_to": null,
            "remark": null
        }),
    );
    assert_eq!(list.code, "PL-SALES-HTTP");
    assert_eq!(list.partner_id, Some(customer.id.to_string()));

    let item: PriceListItemDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/price-lists/{}/items", list.id),
        "price-list-item",
        json!({ "sku_id": sku.id.to_string(), "price": "18.250000" }),
    );
    assert_eq!(item.price_list_id, list.id);
    let items: Vec<PriceListItemDto> =
        server.get(&admin, &format!("/api/price-lists/{}/items", list.id));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].price, decimal("18.25"));

    let resolved: jxc_contracts::ResolvePriceResponse = server.write(
        &admin,
        Method::POST,
        "/api/price-lists/resolve",
        "price-list-resolve",
        json!({
            "kind": "sales",
            "sku_id": sku.id.to_string(),
            "partner_id": customer.id.to_string(),
            "partner_role": "customer",
            "channel": null,
            "at": null,
            "requested_price": "1"
        }),
    );
    assert_eq!(resolved.price, decimal("18.25"));
    assert_eq!(resolved.source, "price_list");
    assert_eq!(resolved.price_list_id.as_deref(), Some(list.id.as_str()));
    assert_eq!(resolved.price_list_code.as_deref(), Some("PL-SALES-HTTP"));

    let page: Page<PriceListDto> = server.get(&admin, "/api/price-lists?kind=sales&limit=10");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].id, list.id);

    let order: SalesOrderDto = server.write(
        &admin,
        Method::POST,
        "/api/sales-orders",
        "price-list-order",
        json!({
            "customer_id": customer.id,
            "warehouse_id": warehouse.id,
            "lines": [{ "product_id": product.id, "quantity": "2", "unit_price": "1" }]
        }),
    );
    assert_eq!(order.lines.len(), 1);
    assert_eq!(order.lines[0].unit_price, decimal("18.25"));
    assert_eq!(order.lines[0].price_source.as_deref(), Some("price_list"));
    assert_eq!(
        order.lines[0].price_list_code.as_deref(),
        Some("PL-SALES-HTTP")
    );
    assert_eq!(order.lines[0].resolved_price, Some(decimal("18.25")));

    let fetched: SalesOrderDto = server.get(&admin, &format!("/api/sales-orders/{}", order.id));
    assert_eq!(
        fetched.lines[0].price_list_id.as_deref(),
        Some(list.id.as_str())
    );
    assert_eq!(fetched.lines[0].resolved_price, Some(decimal("18.25")));

    let conflict: PriceListDto = server.write(
        &admin,
        Method::POST,
        "/api/price-lists",
        "price-list-conflict-create",
        json!({
            "code": "PL-SALES-CONFLICT",
            "name": "冲突销售价格表",
            "kind": "sales",
            "partner_id": customer.id.to_string(),
            "partner_role": "customer",
            "channel": null,
            "priority": 10,
            "effective_from": today,
            "effective_to": null,
            "remark": null
        }),
    );
    server.write::<PriceListItemDto>(
        &admin,
        Method::POST,
        &format!("/api/price-lists/{}/items", conflict.id),
        "price-list-conflict-item",
        json!({ "sku_id": sku.id.to_string(), "price": "19.000000" }),
    );
    let conflict_response = server.write_response(
        &admin,
        Method::POST,
        "/api/price-lists/resolve",
        "price-list-conflict-resolve",
        json!({
            "kind": "sales",
            "sku_id": sku.id.to_string(),
            "partner_id": customer.id.to_string(),
            "partner_role": "customer",
            "channel": null,
            "at": null,
            "requested_price": "1"
        }),
    );
    assert_eq!(
        conflict_response.status(),
        StatusCode::CONFLICT,
        "同优先级同生效期不同价格必须拒绝"
    );
}
