#![cfg(feature = "sqlite")]

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use hmac::{Hmac, KeyInit, Mac};
use jxc_contracts::{
    ApiResponse, ExpiryAlertDto, ExpiryAlertSummaryDto, ExpiryScanResultDto,
    ExpiryWebhookConfigDto, LoginRequest, LoginResponse, Page, StockBillDto,
};
use reqwest::{
    Method, StatusCode,
    blocking::{Client, Response},
    cookie::Jar,
};
use serde_json::{Value, json};
use sha2::Sha256;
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
    process: ServerProcess,
}

impl TestServer {
    fn start() -> Self {
        let port = free_port();
        let database =
            std::env::temp_dir().join(format!("jxc-expiry-notifications-{}.db", Uuid::now_v7()));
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
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut process = ServerProcess { child, database };
        let base = format!("http://127.0.0.1:{port}");
        let health = Client::builder()
            .timeout(Duration::from_millis(500))
            .build()
            .unwrap();
        for _ in 0..100 {
            assert!(process.child.try_wait().unwrap().is_none());
            if health
                .get(format!("{base}/health/ready"))
                .send()
                .is_ok_and(|response| response.status().is_success())
            {
                return Self { base, process };
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("test server did not become ready");
    }

    fn client(&self) -> Client {
        Client::builder()
            .cookie_provider(Arc::new(Jar::default()))
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap()
    }

    fn login(&self, client: &Client, username: &str) -> LoginResponse {
        decode(
            client
                .post(format!("{}/api/auth/login", self.base))
                .json(&LoginRequest {
                    username: username.into(),
                    password: "test-admin-password".into(),
                })
                .send()
                .unwrap(),
        )
    }

    fn write<T: serde::de::DeserializeOwned>(
        &self,
        client: &Client,
        method: Method,
        path: &str,
        key: &str,
        body: Value,
    ) -> T {
        decode(self.write_response(client, method, path, key, body))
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

    fn get(&self, client: &Client, path: &str) -> Response {
        client.get(format!("{}{path}", self.base)).send().unwrap()
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn decode<T: serde::de::DeserializeOwned>(response: Response) -> T {
    let status = response.status();
    let url = response.url().clone();
    let text = response.text().unwrap();
    assert!(status.is_success(), "HTTP {status} {url}: {text}");
    serde_json::from_str::<ApiResponse<T>>(&text)
        .unwrap_or_else(|error| panic!("bad response {error} {url}: {text}"))
        .data
}

#[derive(Clone)]
struct ReceivedWebhook {
    body: Vec<u8>,
    signature: String,
    event_id: String,
    timestamp: String,
}

fn start_webhook_receiver() -> (String, Arc<Mutex<Vec<ReceivedWebhook>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let received = Arc::new(Mutex::new(Vec::new()));
    let shared = received.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let shared = shared.clone();
            thread::spawn(move || {
                if let Err(error) = receive_one(stream, shared) {
                    eprintln!("webhook receiver error: {error}");
                }
            });
        }
    });
    (format!("http://{address}/hooks/expiry"), received)
}

fn receive_one(
    mut stream: TcpStream,
    received: Arc<Mutex<Vec<ReceivedWebhook>>>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut content_length = 0_usize;
    let mut signature = String::new();
    let mut event_id = String::new();
    let mut timestamp = String::new();
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => content_length = value.trim().parse().unwrap_or(0),
                "x-jxc-signature" => signature = value.trim().to_string(),
                "x-jxc-event-id" => event_id = value.trim().to_string(),
                "x-jxc-timestamp" => timestamp = value.trim().to_string(),
                _ => {}
            }
        }
    }
    let mut body = vec![0_u8; content_length];
    reader.read_exact(&mut body)?;
    received.lock().unwrap().push(ReceivedWebhook {
        body,
        signature,
        event_id,
        timestamp,
    });
    stream
        .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
    stream.flush()
}

fn create_warehouse(server: &TestServer, admin: &Client) -> Uuid {
    let warehouse: jxc_contracts::WarehouseDto = server.write(
        admin,
        Method::POST,
        "/api/warehouses",
        "notify-warehouse-create",
        json!({ "code": "NOTIFY-A", "name": "效期通知仓" }),
    );
    warehouse.id
}

fn create_sku(server: &TestServer, admin: &Client) -> Uuid {
    let goods: jxc_contracts::GoodsDto = server.write(
        admin,
        Method::POST,
        "/api/v2/goods",
        "notify-goods-create",
        json!({ "goods_code": "NOTIFY-G", "name": "效期通知商品", "base_unit_name": "个" }),
    );
    let sku: jxc_contracts::SkuDto = server.write(
        admin,
        Method::POST,
        "/api/v2/skus",
        "notify-sku-create",
        json!({ "goods_id": goods.id, "sku_code": "NOTIFY-S", "unit_name": "个", "conversion_rate": "1" }),
    );
    sku.id
}

fn create_scoped_user(
    server: &TestServer,
    tenant_id: Uuid,
    username: &str,
    warehouse: Uuid,
    read: bool,
) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let pool = runtime
        .block_on(sqlx::SqlitePool::connect(
            server.process.database.to_str().unwrap(),
        ))
        .unwrap();
    let password_hash: String = runtime.block_on(async {
        sqlx::query_scalar("SELECT password_hash FROM users WHERE username='admin'")
            .fetch_one(&pool)
            .await
            .unwrap()
    });
    let user_id = Uuid::now_v7();
    runtime.block_on(async {
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES (?1,?2,?3,?4,?5,'sales',1)",
        )
        .bind(user_id.to_string())
        .bind(tenant_id.to_string())
        .bind(username)
        .bind(&password_hash)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO warehouse_scope \
             (id,tenant_id,subject_type,subject_id,warehouse_id,can_read,can_write,created_at) \
             VALUES (?1,?2,'user',?3,?4,?5,0,?6)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(tenant_id.to_string())
        .bind(user_id.to_string())
        .bind(warehouse.to_string())
        .bind(if read { 1_i64 } else { 0 })
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });
}

#[test]
fn expiry_alerts_deduplicate_upgrade_authorize_and_deliver_signed_webhook() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let tenant_id = login.user.tenant_id;
    let warehouse = create_warehouse(&server, &admin);
    let sku = create_sku(&server, &admin);
    let today = chrono::Utc::now().date_naive();

    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "notify-receipt-create",
        json!({
            "bill_type": "purchase_in",
            "warehouse_id": warehouse,
            "lines": [{
                "sku_id": sku, "batch_no": "NOTIFY-BATCH",
                "expire_date": today + chrono::Duration::days(5),
                "quantity": "5", "unit_price": "2"
            }]
        }),
    );
    let submitted: StockBillDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", receipt.id),
        "notify-receipt-submit",
        json!({}),
    );
    let approved: StockBillDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/approve", receipt.id),
        "notify-receipt-approve",
        json!({}),
    );
    assert_eq!(submitted.status, "submitted");
    assert_eq!(approved.status, "approved");
    let executed: StockBillDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", receipt.id),
        "notify-receipt-execute",
        json!({ "lines": [] }),
    );
    assert_eq!(executed.status, "closed");

    let (webhook_url, webhooks) = start_webhook_receiver();
    let invalid = server.write_response(
        &admin,
        Method::PUT,
        "/api/v2/expiry-alerts/webhook-config",
        "notify-webhook-invalid",
        json!({ "enabled": true, "endpoint_url": "https://user:pass@example.com/hook", "signing_secret": "0123456789abcdef" }),
    );
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    let secret = "0123456789abcdef0123456789abcdef";
    let config: ExpiryWebhookConfigDto = server.write(
        &admin,
        Method::PUT,
        "/api/v2/expiry-alerts/webhook-config",
        "notify-webhook-save-1",
        json!({ "enabled": true, "endpoint_url": webhook_url, "signing_secret": secret }),
    );
    assert!(config.enabled);
    assert!(config.has_signing_secret);
    assert_eq!(config.endpoint_url, webhook_url);
    let loaded: ExpiryWebhookConfigDto =
        decode(server.get(&admin, "/api/v2/expiry-alerts/webhook-config"));
    assert!(loaded.has_signing_secret);

    let first: ExpiryScanResultDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/expiry-alerts/scan",
        "notify-scan-request",
        json!({}),
    );
    assert_eq!(first.events, 1);
    let second: ExpiryScanResultDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/expiry-alerts/scan",
        "notify-scan-request-2",
        json!({}),
    );
    assert_eq!(second.events, 0, "重复扫描不应重复通知");

    let page: Page<ExpiryAlertDto> = decode(server.get(
        &admin,
        "/api/v2/expiry-alerts?status=open&limit=20&offset=0",
    ));
    assert_eq!(page.total, 1);
    let alert = &page.items[0];
    assert_eq!(alert.alert_type, "expiring");
    assert_eq!(alert.generation, 1);
    assert!(alert.unread);
    assert_eq!(alert.quantity, "5.0000");
    assert_eq!(alert.sku_code, "NOTIFY-S");
    assert_eq!(alert.warehouse_id, warehouse);
    assert_eq!(alert.days_remaining, 5);
    let alert_id = alert.id;
    let summary: ExpiryAlertSummaryDto =
        decode(server.get(&admin, "/api/v2/expiry-alerts/summary"));
    assert_eq!(summary.unread, 1);
    assert_eq!(summary.expiring_unread, 1);

    let deadline = Instant::now() + Duration::from_secs(10);
    while webhooks.lock().unwrap().is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(100));
    }
    let delivered = webhooks.lock().unwrap().clone();
    assert_eq!(delivered.len(), 1, "Outbox 应投递一次 Webhook");
    let delivery = &delivered[0];
    let payload: Value = serde_json::from_slice(&delivery.body).unwrap();
    assert_eq!(payload["event"], "stock.expiry_alert.raised");
    assert_eq!(payload["data"]["alert_id"], alert_id.to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(delivery.timestamp.as_bytes());
    mac.update(b".");
    mac.update(delivery.event_id.as_bytes());
    mac.update(b".");
    mac.update(&delivery.body);
    let expected = format!("sha256={}", hex(&mac.finalize().into_bytes()));
    assert_eq!(delivery.signature, expected);

    create_scoped_user(&server, tenant_id, "notify-no-scope", warehouse, false);
    let no_scope = server.client();
    server.login(&no_scope, "notify-no-scope");
    let hidden: Page<ExpiryAlertDto> =
        decode(server.get(&no_scope, "/api/v2/expiry-alerts?limit=20&offset=0"));
    assert_eq!(hidden.total, 0);
    let forbidden = server.write_response(
        &no_scope,
        Method::POST,
        &format!("/api/v2/expiry-alerts/{alert_id}/read"),
        "notify-hidden-read",
        json!({}),
    );
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    create_scoped_user(&server, tenant_id, "notify-reader", warehouse, true);
    let reader = server.client();
    server.login(&reader, "notify-reader");
    let read = server.write_response(
        &reader,
        Method::POST,
        &format!("/api/v2/expiry-alerts/{alert_id}/read"),
        "notify-reader-read",
        json!({}),
    );
    assert!(read.status().is_success());
    let summary: ExpiryAlertSummaryDto =
        decode(server.get(&reader, "/api/v2/expiry-alerts/summary"));
    assert_eq!(summary.unread, 0);
    let forbidden = server.write_response(
        &reader,
        Method::POST,
        &format!("/api/v2/expiry-alerts/{alert_id}/handle"),
        "notify-reader-handle",
        json!({ "remark": "越权处理" }),
    );
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    let handled: ExpiryAlertDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/expiry-alerts/{alert_id}/handle"),
        "notify-handle-1",
        json!({ "remark": "已通知门店优先使用" }),
    );
    assert_eq!(handled.status, "handled");
    assert_eq!(handled.handle_remark.as_deref(), Some("已通知门店优先使用"));
    let replay: ExpiryAlertDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/expiry-alerts/{alert_id}/handle"),
        "notify-handle-1",
        json!({ "remark": "重试请求" }),
    );
    assert_eq!(replay.handle_remark, handled.handle_remark);

    // Aging the same batch across the expiry boundary upgrades the shared alert
    // exactly once and creates a second webhook generation.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(server.process.database.to_str().unwrap())
            .await
            .unwrap();
        sqlx::query("UPDATE stocks SET expire_date='2020-01-01' WHERE tenant_id=?1 AND sku_id=?2")
            .bind(tenant_id.to_string())
            .bind(sku.to_string())
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    });
    let upgraded: ExpiryScanResultDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/expiry-alerts/scan",
        "notify-scan-upgrade",
        json!({}),
    );
    assert_eq!(upgraded.events, 1);
    let page: Page<ExpiryAlertDto> = decode(server.get(
        &admin,
        "/api/v2/expiry-alerts?status=open&limit=20&offset=0",
    ));
    assert_eq!(page.items[0].alert_type, "expired");
    assert_eq!(page.items[0].generation, 2);
    assert_eq!(page.items[0].status, "open");
    assert!(page.items[0].unread, "新提醒代数应重新计为未读");
    assert!(page.items[0].handled_at.is_none());

    let deadline = Instant::now() + Duration::from_secs(10);
    while webhooks.lock().unwrap().len() < 2 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(webhooks.lock().unwrap().len(), 2);

    // Consuming the expired stock resolves the existing alert without another
    // notification or any quantity adjustment outside the stock bill ledger.
    let issue: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "notify-issue-create",
        json!({
            "bill_type": "damage",
            "warehouse_id": warehouse,
            "reason": "过期销毁",
            "responsible_employee_id": employee_id(&server, &admin),
            "lines": [{ "sku_id": sku, "batch_no": "NOTIFY-BATCH", "quantity": "5", "direction": "out" }]
        }),
    );
    let submitted: StockBillDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", issue.id),
        "notify-issue-submit",
        json!({}),
    );
    assert_eq!(submitted.status, "submitted");
    server.write::<StockBillDto>(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/approve", issue.id),
        "notify-issue-approve",
        json!({}),
    );
    server.write::<StockBillDto>(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", issue.id),
        "notify-issue-execute",
        json!({
            "lines": [{ "detail_id": issue.details[0].id, "quantity": "5" }],
            "release_expired": true,
            "release_reason": "过期销毁"
        }),
    );
    let resolved_scan: ExpiryScanResultDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/expiry-alerts/scan",
        "notify-scan-resolve",
        json!({}),
    );
    assert_eq!(resolved_scan.events, 0);
    let resolved: Page<ExpiryAlertDto> = decode(server.get(
        &admin,
        "/api/v2/expiry-alerts?status=resolved&limit=20&offset=0",
    ));
    assert_eq!(resolved.total, 1);
    assert!(resolved.items[0].resolved_at.is_some());
}

fn employee_id(server: &TestServer, admin: &Client) -> Uuid {
    let employees: Vec<jxc_contracts::EmployeeDto> = decode(server.get(admin, "/api/employees"));
    if let Some(employee) = employees.first() {
        return employee.id;
    }
    let employee: jxc_contracts::EmployeeDto = server.write(
        admin,
        Method::POST,
        "/api/employees",
        "notify-employee-create",
        json!({ "code": "NOTIFY-EMP", "name": "销毁责任人", "roles": ["warehouse"], "active": true }),
    );
    employee.id
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::new();
    for byte in bytes {
        output.push(char::from(HEX[(byte >> 4) as usize]));
        output.push(char::from(HEX[(byte & 15) as usize]));
    }
    output
}
