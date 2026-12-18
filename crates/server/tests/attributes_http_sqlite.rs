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
    ApiResponse, AttributeDefinitionDto, GoodsAttributeValueDto, GoodsDto, LoginRequest, Page,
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
        let database =
            std::env::temp_dir().join(format!("jxc-attributes-http-{}.db", Uuid::now_v7()));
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
fn attribute_definition_http_enforces_type_length_version_and_status() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin);
    let goods: GoodsDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/goods",
        "attribute-goods",
        json!({ "goods_code": "G-ATTR-HTTP", "name": "属性测试商品", "base_unit_name": "个" }),
    );
    let today = chrono::Utc::now().date_naive().to_string();

    let draft: AttributeDefinitionDto = server.write(
        &admin,
        Method::POST,
        "/api/attribute-definitions",
        "attribute-create-draft",
        json!({
            "code": "SHELF_LIFE",
            "name": "保质期说明",
            "value_type": "text",
            "version": "v1",
            "effective_from": today,
            "effective_to": null,
            "max_length": 4,
            "options": [],
            "industry_code": "sample",
            "remark": null
        }),
    );
    assert_eq!(draft.status, "draft");

    let inactive_value = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/goods/{}/attributes", goods.id),
        "attribute-inactive-value",
        json!({ "goods_id": goods.id, "definition_id": draft.id, "value": "AB" }),
    );
    assert_eq!(inactive_value.status(), StatusCode::BAD_REQUEST);

    let duplicate: StatusCode = server
        .write_response(
            &admin,
            Method::POST,
            "/api/attribute-definitions",
            "attribute-duplicate-version",
            json!({
                "code": "SHELF_LIFE",
                "name": "保质期说明",
                "value_type": "text",
                "version": "v1",
                "effective_from": today,
                "effective_to": null,
                "max_length": 4,
                "options": [],
                "industry_code": "sample",
                "remark": null
            }),
        )
        .status();
    assert_eq!(duplicate, StatusCode::CONFLICT);

    let active: AttributeDefinitionDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/attribute-definitions/{}", draft.id),
        "attribute-activate",
        json!({
            "name": "保质期说明",
            "version": "v1",
            "status": "active",
            "effective_from": today,
            "effective_to": null,
            "max_length": 4,
            "options": [],
            "industry_code": "sample",
            "remark": null
        }),
    );
    assert_eq!(active.status, "active");

    let too_long = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/goods/{}/attributes", goods.id),
        "attribute-too-long",
        json!({ "goods_id": goods.id, "definition_id": active.id, "value": "ABCDE" }),
    );
    assert_eq!(too_long.status(), StatusCode::BAD_REQUEST);

    let value: GoodsAttributeValueDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/goods/{}/attributes", goods.id),
        "attribute-value-ok",
        json!({ "goods_id": goods.id, "definition_id": active.id, "value": "  AB  " }),
    );
    assert_eq!(value.value, "AB");
    assert_eq!(value.definition_code, "SHELF_LIFE");

    let values: Vec<GoodsAttributeValueDto> = server.write(
        &admin,
        Method::GET,
        &format!("/api/goods/{}/attributes", goods.id),
        "attribute-list-values",
        json!({}),
    );
    assert_eq!(values.len(), 1);

    let page: Page<AttributeDefinitionDto> = server.write(
        &admin,
        Method::GET,
        "/api/attribute-definitions?status=active&industry_code=sample",
        "attribute-list-active",
        json!({}),
    );
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].id, active.id);
}
