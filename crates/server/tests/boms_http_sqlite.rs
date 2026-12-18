#![cfg(feature = "sqlite")]

use std::{
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::Duration,
};

use jxc_contracts::{ApiResponse, BomDto, BomItemDto, GoodsDto, LoginRequest};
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
        let database = std::env::temp_dir().join(format!("jxc-boms-http-{}.db", Uuid::now_v7()));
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

fn create_goods(server: &TestServer, admin: &Client, code: &str) -> GoodsDto {
    server.write(
        admin,
        Method::POST,
        "/api/v2/goods",
        &format!("bom-goods-{code}"),
        json!({ "goods_code": code, "name": format!("{code} 物料"), "base_unit_name": "个" }),
    )
}

#[test]
fn bom_http_enforces_version_default_and_goods_references() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin);
    let parent = create_goods(&server, &admin, "G-BOM-HTTP-P");
    let material = create_goods(&server, &admin, "G-BOM-HTTP-M");
    let today = chrono::Utc::now().date_naive().to_string();

    let first: BomDto = server.write(
        &admin,
        Method::POST,
        "/api/boms",
        "bom-create-v1",
        json!({
            "goods_id": parent.id,
            "version": "V1",
            "is_default": true,
            "effective_from": today,
            "effective_to": null,
            "remark": null
        }),
    );
    assert_eq!(first.version, "V1");
    assert_eq!(first.status, "active");

    let duplicate = server.write_response(
        &admin,
        Method::POST,
        "/api/boms",
        "bom-create-duplicate",
        json!({
            "goods_id": parent.id,
            "version": "V1",
            "is_default": false,
            "effective_from": today,
            "effective_to": null,
            "remark": null
        }),
    );
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);

    let second: BomDto = server.write(
        &admin,
        Method::POST,
        "/api/boms",
        "bom-create-v2",
        json!({
            "goods_id": parent.id,
            "version": "V2",
            "is_default": false,
            "effective_from": today,
            "effective_to": null,
            "remark": null
        }),
    );
    assert_eq!(second.status, "draft");

    let self_item = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/boms/{}/items", second.id),
        "bom-item-self",
        json!({ "material_goods_id": parent.id, "quantity": "1" }),
    );
    assert_eq!(self_item.status(), StatusCode::BAD_REQUEST);

    let item: BomItemDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/boms/{}/items", second.id),
        "bom-item-material",
        json!({ "material_goods_id": material.id, "quantity": "2.500000" }),
    );
    assert_eq!(item.material_goods_id, material.id.to_string());
    assert_eq!(
        item.quantity,
        "2.500000".parse::<rust_decimal::Decimal>().unwrap()
    );

    let promoted: BomDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/boms/{}", second.id),
        "bom-promote-v2",
        json!({
            "version": "V2",
            "is_default": true,
            "is_enabled": true,
            "effective_from": today,
            "effective_to": null,
            "remark": null
        }),
    );
    assert_eq!(promoted.status, "active");

    let delete_default = server.write_response(
        &admin,
        Method::DELETE,
        &format!("/api/boms/{}", second.id),
        "bom-delete-default",
        json!({}),
    );
    assert_eq!(delete_default.status(), StatusCode::CONFLICT);

    let demoted: BomDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/boms/{}", first.id),
        "bom-promote-v1",
        json!({
            "version": "V1",
            "is_default": true,
            "is_enabled": true,
            "effective_from": today,
            "effective_to": null,
            "remark": null
        }),
    );
    assert_eq!(demoted.status, "active");
    let deleted = server.write_response(
        &admin,
        Method::DELETE,
        &format!("/api/boms/{}", second.id),
        "bom-delete-v2",
        json!({}),
    );
    assert_eq!(deleted.status(), StatusCode::OK);
}
