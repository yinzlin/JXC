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
    ApiResponse, GoodsDto, LoginRequest, Page, SerialNumberDto, SkuDto, WarehouseDto,
};
use reqwest::{
    Method, StatusCode,
    blocking::{Client, Response},
    cookie::Jar,
};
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
        let database = std::env::temp_dir().join(format!("jxc-serial-http-{}.db", Uuid::now_v7()));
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

    fn login(&self, client: &Client) {
        let response = client
            .post(format!("{}/api/auth/login", self.base))
            .json(&LoginRequest {
                username: "admin".into(),
                password: "test-admin-password".into(),
            })
            .send()
            .unwrap();
        assert!(response.status().is_success());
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

#[test]
fn serial_number_http_lifecycle_respects_specific_cost_layer() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin);

    let goods: GoodsDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/goods",
        "serial-goods",
        json!({ "goods_code": "G-SN-HTTP", "name": "序列号商品", "base_unit_name": "个" }),
    );
    let sku: SkuDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/skus",
        "serial-sku",
        json!({
            "goods_id": goods.id,
            "sku_code": "SKU-SN-HTTP",
            "unit_name": "个",
            "conversion_rate": "1"
        }),
    );
    let warehouse: WarehouseDto = server.write(
        &admin,
        Method::POST,
        "/api/warehouses",
        "serial-warehouse",
        json!({ "code": "SN-WH", "name": "序列号仓库" }),
    );
    let layer = Uuid::now_v7().to_string();

    let registered: Vec<SerialNumberDto> = server.write(
        &admin,
        Method::POST,
        "/api/serial-numbers",
        "serial-register",
        json!({
            "sku_id": sku.id,
            "warehouse_id": warehouse.id,
            "serial_numbers": ["SN-HTTP-1", "SN-HTTP-2"],
            "cost_layer_id": layer,
            "remark": "入库登记"
        }),
    );
    assert_eq!(registered.len(), 2);
    assert!(registered.iter().all(|item| item.status == "in_stock"));
    assert!(
        registered
            .iter()
            .all(|item| item.cost_layer_id.as_deref() == Some(layer.as_str()))
    );

    let duplicate = server.write_response(
        &admin,
        Method::POST,
        "/api/serial-numbers",
        "serial-duplicate",
        json!({
            "sku_id": sku.id,
            "warehouse_id": warehouse.id,
            "serial_numbers": ["SN-HTTP-1"],
            "cost_layer_id": null,
            "remark": null
        }),
    );
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);

    let wrong_layer = server.write_response(
        &admin,
        Method::POST,
        "/api/serial-numbers/issue",
        "serial-wrong-layer",
        json!({
            "serial_numbers": ["SN-HTTP-1"],
            "cost_layer_id": Uuid::now_v7().to_string(),
            "reference_type": "sales_bill",
            "reference_id": "SB-WRONG"
        }),
    );
    assert_eq!(wrong_layer.status(), StatusCode::CONFLICT);

    let issued: Vec<SerialNumberDto> = server.write(
        &admin,
        Method::POST,
        "/api/serial-numbers/issue",
        "serial-issue",
        json!({
            "serial_numbers": ["SN-HTTP-1"],
            "cost_layer_id": layer,
            "reference_type": "sales_bill",
            "reference_id": "SB-1"
        }),
    );
    assert_eq!(issued[0].status, "shipped");
    assert_eq!(issued[0].reference_id.as_deref(), Some("SB-1"));

    let duplicate_issue = server.write_response(
        &admin,
        Method::POST,
        "/api/serial-numbers/issue",
        "serial-issue-again",
        json!({
            "serial_numbers": ["SN-HTTP-1"],
            "cost_layer_id": layer,
            "reference_type": "sales_bill",
            "reference_id": "SB-2"
        }),
    );
    assert_eq!(duplicate_issue.status(), StatusCode::CONFLICT);

    let page: Page<SerialNumberDto> = server.write(
        &admin,
        Method::GET,
        "/api/serial-numbers?status=shipped",
        "serial-list-shipped",
        json!({}),
    );
    assert_eq!(page.total, 1);

    let returned: Vec<SerialNumberDto> = server.write(
        &admin,
        Method::POST,
        "/api/serial-numbers/return",
        "serial-return",
        json!({
            "serial_numbers": ["SN-HTTP-1"],
            "reference_type": "return_bill",
            "reference_id": "RB-1"
        }),
    );
    assert_eq!(returned[0].status, "in_stock");
    assert_eq!(returned[0].reference_id.as_deref(), Some("RB-1"));

    let missing_layer = server.write_response(
        &admin,
        Method::POST,
        "/api/serial-numbers/issue",
        "serial-missing-layer",
        json!({
            "serial_numbers": ["SN-HTTP-1"],
            "cost_layer_id": null,
            "reference_type": "sales_bill",
            "reference_id": "SB-3"
        }),
    );
    assert_eq!(missing_layer.status(), StatusCode::BAD_REQUEST);
}
