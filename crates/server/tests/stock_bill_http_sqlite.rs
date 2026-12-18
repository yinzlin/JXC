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
    ApiResponse, CostLayerDto, LoginRequest, LoginResponse, StockBalanceV2Dto, StockBillDto,
};
use reqwest::{
    Method, StatusCode,
    blocking::{Client, Response},
    cookie::Jar,
};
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

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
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
            std::env::temp_dir().join(format!("jxc-stock-bill-http-{}.db", Uuid::now_v7()));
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

    fn get_response(&self, client: &Client, path: &str) -> Response {
        client.get(format!("{}{path}", self.base)).send().unwrap()
    }
}

fn decode<T: serde::de::DeserializeOwned>(response: Response) -> T {
    let status = response.status();
    let url = response.url().clone();
    let text = response.text().unwrap();
    assert!(status.is_success(), "HTTP {status} {url}: {text}");
    serde_json::from_str::<ApiResponse<T>>(&text)
        .unwrap_or_else(|error| panic!("响应格式错误: {error}: {text}"))
        .data
}

fn create_warehouse(server: &TestServer, admin: &Client, code: &str) -> Uuid {
    let warehouse: jxc_contracts::WarehouseDto = server.write(
        admin,
        Method::POST,
        "/api/warehouses",
        &format!("warehouse-{code}"),
        json!({ "code": code, "name": format!("{code}仓") }),
    );
    warehouse.id
}

fn create_sku(server: &TestServer, admin: &Client) -> (Uuid, Uuid) {
    let goods: jxc_contracts::GoodsDto = server.write(
        admin,
        Method::POST,
        "/api/v2/goods",
        "goods-sale-http-0001",
        json!({
            "goods_code": "G-SALE-HTTP",
            "name": "销售出库测试商品",
            "base_unit_name": "个"
        }),
    );
    let sku: jxc_contracts::SkuDto = server.write(
        admin,
        Method::POST,
        "/api/v2/skus",
        "sku-sale-http-0001",
        json!({
            "goods_id": goods.id,
            "sku_code": "SKU-SALE-HTTP",
            "unit_name": "个",
            "conversion_rate": "1"
        }),
    );
    (goods.id, sku.id)
}

fn stock_bill_body(warehouse: Uuid, sku: Uuid, quantity: &str) -> Value {
    json!({
        "bill_type": "purchase_in",
        "warehouse_id": warehouse,
        "lines": [{ "sku_id": sku, "quantity": quantity, "unit_price": "2.5" }]
    })
}

fn approve_and_execute(
    server: &TestServer,
    client: &Client,
    bill: &StockBillDto,
    quantity: Option<&str>,
    key: &str,
) -> StockBillDto {
    let submitted: StockBillDto = server.write(
        client,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", bill.id),
        &format!("{key}-submit"),
        json!({}),
    );
    let approved: StockBillDto = server.write(
        client,
        Method::POST,
        &format!("/api/stock-bills/{}/approve", bill.id),
        &format!("{key}-approve"),
        json!({}),
    );
    assert_eq!(submitted.status, "submitted");
    assert_eq!(approved.status, "approved");
    server.write(
        client,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", bill.id),
        &format!("{key}-execute"),
        json!({
            "lines": quantity.map(|quantity| {
                json!([{ "detail_id": bill.details[0].id, "quantity": quantity }])
            }).unwrap_or_else(|| json!([]))
        }),
    )
}

#[test]
fn sales_partial_shipment_void_overexecute_and_warehouse_scope() {
    let server = TestServer::start();
    let admin = server.client();
    let admin_login = server.login(&admin, "admin");
    assert_eq!(admin_login.user.role, "admin");
    let warehouse = create_warehouse(&server, &admin, "SALE-A");
    let other_warehouse = create_warehouse(&server, &admin, "SALE-B");
    let (_, sku) = create_sku(&server, &admin);

    // Give the main warehouse ten units through the unified bill ledger.
    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "purchase-http-create-0001",
        stock_bill_body(warehouse, sku, "10"),
    );
    approve_and_execute(&server, &admin, &receipt, None, "purchase-http");

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let pool = runtime
        .block_on(sqlx::SqlitePool::connect(
            server
                .process
                .database
                .to_str()
                .expect("temporary SQLite path"),
        ))
        .unwrap();
    let password_hash: String = runtime.block_on(async {
        sqlx::query_scalar("SELECT password_hash FROM users WHERE username='admin'")
            .fetch_one(&pool)
            .await
            .unwrap()
    });
    let sales_user = Uuid::now_v7();
    let tenant_id = admin_login.user.tenant_id;
    runtime
        .block_on(
            sqlx::query(
                "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
                 VALUES (?1,?2,'sales-http',?3,'销售测试员','sales',1)",
            )
            .bind(sales_user.to_string())
            .bind(tenant_id.to_string())
            .bind(&password_hash)
            .execute(&pool),
        )
        .unwrap();
    runtime
        .block_on(
            sqlx::query(
                "INSERT INTO warehouse_scope \
                 (id,tenant_id,subject_type,subject_id,warehouse_id,can_read,can_write,created_at) \
                 VALUES (?1,?2,'user',?3,?4,1,1,?5)",
            )
            .bind(Uuid::now_v7().to_string())
            .bind(tenant_id.to_string())
            .bind(sales_user.to_string())
            .bind(warehouse.to_string())
            .bind(chrono::Utc::now().to_rfc3339())
            .execute(&pool),
        )
        .unwrap();
    runtime.block_on(pool.close());

    let sales = server.client();
    server.login(&sales, "sales-http");

    let sale_body = json!({
        "bill_type": "sale_out",
        "warehouse_id": warehouse,
        "lines": [{ "sku_id": sku, "quantity": "8", "unit_price": "4" }]
    });
    let sale: StockBillDto = server.write(
        &sales,
        Method::POST,
        "/api/stock-bills",
        "sale-http-create-0001",
        sale_body,
    );
    let submitted: StockBillDto = server.write(
        &sales,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", sale.id),
        "sale-http-submit-0001",
        json!({}),
    );
    let approved: StockBillDto = server.write(
        &sales,
        Method::POST,
        &format!("/api/stock-bills/{}/approve", sale.id),
        "sale-http-approve-0001",
        json!({}),
    );
    assert_eq!(submitted.status, "submitted");
    assert_eq!(approved.status, "approved");

    let first: StockBillDto = server.write(
        &sales,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", sale.id),
        "sale-http-execute-0001",
        json!({ "lines": [{ "detail_id": sale.details[0].id, "quantity": "3" }] }),
    );
    assert_eq!(first.status, "executing");
    assert_eq!(first.details[0].executed_quantity, "3.0000");
    assert_eq!(first.details[0].cost_amount.as_deref(), Some("7.5000"));

    let over = server.write_response(
        &sales,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", sale.id),
        "sale-http-execute-over",
        json!({ "lines": [{ "detail_id": sale.details[0].id, "quantity": "6" }] }),
    );
    assert_eq!(over.status(), StatusCode::BAD_REQUEST);

    let second: StockBillDto = server.write(
        &sales,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", sale.id),
        "sale-http-execute-0002",
        json!({ "lines": [{ "detail_id": sale.details[0].id, "quantity": "5" }] }),
    );
    assert_eq!(second.status, "closed");
    assert_eq!(second.details[0].executed_quantity, "8.0000");
    assert_eq!(second.details[0].cost_amount.as_deref(), Some("20.0000"));

    let replay: StockBillDto = server.write(
        &sales,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", sale.id),
        "sale-http-execute-0002",
        json!({ "lines": [{ "detail_id": sale.details[0].id, "quantity": "5" }] }),
    );
    assert_eq!(replay.status, "closed");

    // Direct construction for an unauthorized warehouse must be forbidden.
    let forbidden_create = server.write_response(
        &sales,
        Method::POST,
        "/api/stock-bills",
        "sale-http-other-create",
        json!({
            "bill_type": "sale_out",
            "warehouse_id": other_warehouse,
            "lines": [{ "sku_id": sku, "quantity": "1" }]
        }),
    );
    assert_eq!(forbidden_create.status(), StatusCode::FORBIDDEN);

    // A bill in the other warehouse is visible to admin, but not to this sales user.
    let other_receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "other-purchase-create-0001",
        stock_bill_body(other_warehouse, sku, "2"),
    );
    let denied = server.get_response(&sales, &format!("/api/stock-bills/{}", other_receipt.id));
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);

    // A different tenant cannot discover the bill even when it knows the UUID.
    runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(server.process.database.to_str().unwrap())
            .await
            .unwrap();
        let other_tenant = Uuid::now_v7().to_string();
        let other_user = Uuid::now_v7().to_string();
        sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'其他租户')")
            .bind(&other_tenant)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES (?1,?2,'other-http',?3,'其他租户','sales',1)",
        )
        .bind(&other_user)
        .bind(&other_tenant)
        .bind(&password_hash)
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });
    let other_tenant_api = server.client();
    server.login(&other_tenant_api, "other-http");
    let cross_tenant =
        server.get_response(&other_tenant_api, &format!("/api/stock-bills/{}", sale.id));
    assert_eq!(cross_tenant.status(), StatusCode::NOT_FOUND);

    // Listing stocks must only return the authorized warehouse.
    let balances: Vec<StockBalanceV2Dto> =
        decode(server.get_response(&sales, "/api/v2/stocks?limit=200"));
    assert_eq!(balances.len(), 1);
    assert_eq!(balances[0].warehouse_id, warehouse);
    assert_eq!(balances[0].quantity, "2.0000");

    // A draft bill can be voided; voided bills cannot execute or post stock.
    let void_bill: StockBillDto = server.write(
        &sales,
        Method::POST,
        "/api/stock-bills",
        "void-sale-create-0001",
        json!({
            "bill_type": "sale_out",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "quantity": "1" }]
        }),
    );
    let voided: StockBillDto = server.write(
        &sales,
        Method::POST,
        &format!("/api/stock-bills/{}/void", void_bill.id),
        "void-sale-0001",
        json!({}),
    );
    assert_eq!(voided.status, "void");
    let execute_void = server.write_response(
        &sales,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", void_bill.id),
        "void-sale-execute-0001",
        json!({}),
    );
    assert_eq!(execute_void.status(), StatusCode::CONFLICT);

    let final_bill: StockBillDto =
        decode(server.get_response(&admin, &format!("/api/stock-bills/{}", sale.id)));
    assert_eq!(final_bill.details[0].executed_quantity, "8.0000");
    assert_eq!(final_bill.status, "closed");

    let flow_count: i64 = runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(server.process.database.to_str().unwrap())
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM stock_flows WHERE reference_type='stock_bill' \
                 AND reference_id=?1 AND direction='out'",
        )
        .bind(sale.id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        pool.close().await;
        count
    });
    assert_eq!(flow_count, 2, "重放、超量和作废执行不得新增出库流水");
}

#[test]
fn purchase_multiple_receipts_overreceive_replay_and_void() {
    let server = TestServer::start();
    let admin = server.client();
    let admin_login = server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "RECEIPT-A");
    let (_, sku) = create_sku(&server, &admin);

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
    let purchaser = Uuid::now_v7();
    runtime
        .block_on(
            sqlx::query(
                "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
                 VALUES (?1,?2,'purchase-http',?3,'采购测试员','purchaser',1)",
            )
            .bind(purchaser.to_string())
            .bind(admin_login.user.tenant_id.to_string())
            .bind(&password_hash)
            .execute(&pool),
        )
        .unwrap();
    runtime
        .block_on(
            sqlx::query(
                "INSERT INTO warehouse_scope \
                 (id,tenant_id,subject_type,subject_id,warehouse_id,can_read,can_write,created_at) \
                 VALUES (?1,?2,'user',?3,?4,1,1,?5)",
            )
            .bind(Uuid::now_v7().to_string())
            .bind(admin_login.user.tenant_id.to_string())
            .bind(purchaser.to_string())
            .bind(warehouse.to_string())
            .bind(chrono::Utc::now().to_rfc3339())
            .execute(&pool),
        )
        .unwrap();
    runtime.block_on(pool.close());

    let purchase = server.client();
    server.login(&purchase, "purchase-http");

    let bill: StockBillDto = server.write(
        &purchase,
        Method::POST,
        "/api/stock-bills",
        "purchase-multi-create-0001",
        stock_bill_body(warehouse, sku, "12"),
    );
    let detail_id = bill.details[0].id;
    let first = approve_and_execute(&server, &purchase, &bill, Some("4"), "purchase-multi-first");
    assert_eq!(first.status, "executing");
    assert_eq!(first.details[0].executed_quantity, "4.0000");
    assert_eq!(first.details[0].cost_amount.as_deref(), Some("10.0000"));

    let second: StockBillDto = server.write(
        &purchase,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", bill.id),
        "purchase-multi-receipt-0002",
        json!({ "lines": [{ "detail_id": detail_id, "quantity": "5" }] }),
    );
    assert_eq!(second.status, "executing");
    assert_eq!(second.details[0].executed_quantity, "9.0000");
    assert_eq!(second.details[0].cost_amount.as_deref(), Some("22.5000"));

    // Remaining quantity is three; a four-unit receipt must roll back fully.
    let over = server.write_response(
        &purchase,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", bill.id),
        "purchase-multi-over-receive",
        json!({ "lines": [{ "detail_id": detail_id, "quantity": "4" }] }),
    );
    assert_eq!(over.status(), StatusCode::BAD_REQUEST);

    let third: StockBillDto = server.write(
        &purchase,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", bill.id),
        "purchase-multi-receipt-0003",
        json!({ "lines": [{ "detail_id": detail_id, "quantity": "3" }] }),
    );
    assert_eq!(third.status, "closed");
    assert_eq!(third.details[0].executed_quantity, "12.0000");
    assert_eq!(third.details[0].cost_amount.as_deref(), Some("30.0000"));
    assert_eq!(third.details[0].cost_price.as_deref(), Some("2.500000"));

    let replay: StockBillDto = server.write(
        &purchase,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", bill.id),
        "purchase-multi-receipt-0003",
        json!({ "lines": [{ "detail_id": detail_id, "quantity": "3" }] }),
    );
    assert_eq!(replay.status, "closed");
    assert_eq!(replay.details[0].executed_quantity, "12.0000");

    // A submitted purchase bill can be voided and must never post a receipt.
    let cancelled: StockBillDto = server.write(
        &purchase,
        Method::POST,
        "/api/stock-bills",
        "purchase-cancel-create-0001",
        stock_bill_body(warehouse, sku, "1"),
    );
    let submitted: StockBillDto = server.write(
        &purchase,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", cancelled.id),
        "purchase-cancel-submit-0001",
        json!({}),
    );
    assert_eq!(submitted.status, "submitted");
    let voided: StockBillDto = server.write(
        &purchase,
        Method::POST,
        &format!("/api/stock-bills/{}/void", cancelled.id),
        "purchase-cancel-void-0001",
        json!({}),
    );
    assert_eq!(voided.status, "void");
    let execute_void = server.write_response(
        &purchase,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", cancelled.id),
        "purchase-cancel-execute-0001",
        json!({}),
    );
    assert_eq!(execute_void.status(), StatusCode::CONFLICT);

    let (quantity, amount, flow_count, execution_count, void_flow_count): (
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(server.process.database.to_str().unwrap())
            .await
            .unwrap();
        let stock: (i64, i64) =
            sqlx::query_as("SELECT qty,total_amount FROM stocks WHERE warehouse_id=?1")
                .bind(warehouse.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
        let flows: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM stock_flows \
             WHERE bill_id=?1 AND bill_detail_id IS NOT NULL AND direction='in'",
        )
        .bind(bill.id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        let executions: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM stock_bill_executions WHERE bill_id=?1")
                .bind(bill.id.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
        let void_flows: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows WHERE bill_id=?1")
                .bind(cancelled.id.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
        pool.close().await;
        (stock.0, stock.1, flows, executions, void_flows)
    });
    assert_eq!((quantity, amount), (120_000, 300_000));
    let cost_flow_count: i64 = runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(server.process.database.to_str().unwrap())
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM stock_cost_flows \
             WHERE bill_id=?1 AND bill_detail_id=?2 AND amount>0",
        )
        .bind(bill.id.to_string())
        .bind(detail_id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        pool.close().await;
        count
    });
    assert_eq!(flow_count, 3, "三次合法收货各生成一条不可变流水");
    assert_eq!(cost_flow_count, 3, "成本流水同样可追溯到单据明细");
    assert_eq!(execution_count, 3, "超量失败与重放不增加执行记录");
    assert_eq!(void_flow_count, 0, "作废单不能产生库存流水");
}

fn employee_id(server: &TestServer, admin: &Client) -> Uuid {
    let employee: jxc_contracts::EmployeeDto = server.write(
        admin,
        Method::POST,
        "/api/employees",
        "mixed-employee-create-0001",
        json!({
            "code": "EMP-MIXED",
            "name": "仓储责任人",
            "roles": ["warehouse"],
            "active": true
        }),
    );
    employee.id
}

fn approve(server: &TestServer, client: &Client, bill: &StockBillDto, key: &str) {
    let submitted: StockBillDto = server.write(
        client,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", bill.id),
        &format!("{key}-submit"),
        json!({}),
    );
    assert_eq!(submitted.status, "submitted");
    let approved: StockBillDto = server.write(
        client,
        Method::POST,
        &format!("/api/stock-bills/{}/approve", bill.id),
        &format!("{key}-approve"),
        json!({}),
    );
    assert_eq!(approved.status, "approved");
}

fn execute_lines(
    server: &TestServer,
    client: &Client,
    bill: &StockBillDto,
    key: &str,
    lines: Value,
) -> StockBillDto {
    server.write(
        client,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", bill.id),
        key,
        json!({ "lines": lines }),
    )
}

#[test]
fn transfer_count_and_damage_use_directional_ledger() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let source = create_warehouse(&server, &admin, "MIX-SRC");
    let target = create_warehouse(&server, &admin, "MIX-DST");
    let (_, sku) = create_sku(&server, &admin);

    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "mixed-receipt-create-0001",
        stock_bill_body(source, sku, "10"),
    );
    approve_and_execute(&server, &admin, &receipt, None, "mixed-receipt");

    let transfer: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "transfer-create-0001",
        json!({
            "bill_type": "transfer",
            "warehouse_id": source,
            "target_warehouse_id": target,
            "lines": [{ "sku_id": sku, "quantity": "4" }]
        }),
    );
    approve(&server, &admin, &transfer, "transfer");
    let transferred = execute_lines(
        &server,
        &admin,
        &transfer,
        "transfer-execute-0001",
        json!([{ "detail_id": transfer.details[0].id, "quantity": "4" }]),
    );
    assert_eq!(transferred.status, "closed");
    assert_eq!(
        transferred.details[0].cost_amount.as_deref(),
        Some("10.0000")
    );

    let count: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "check-create-0001",
        json!({
            "bill_type": "check",
            "warehouse_id": source,
            "lines": [{ "sku_id": sku, "quantity": "0" }]
        }),
    );
    assert_eq!(count.details[0].quantity, "6.0000", "创建时冻结账面数量");
    approve(&server, &admin, &count, "check");
    let counted = execute_lines(
        &server,
        &admin,
        &count,
        "check-execute-0001",
        json!([{ "detail_id": count.details[0].id, "quantity": "5" }]),
    );
    assert_eq!(counted.status, "closed");
    assert_eq!(
        counted.details[0].counted_quantity.as_deref(),
        Some("5.0000")
    );
    assert_eq!(counted.details[0].cost_amount.as_deref(), Some("2.5000"));

    let responsible = employee_id(&server, &admin);
    let missing_reason: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "damage-missing-reason-0001",
        json!({
            "bill_type": "damage",
            "warehouse_id": source,
            "lines": [{ "sku_id": sku, "quantity": "1", "direction": "out" }]
        }),
    );
    let damage = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", missing_reason.id),
        "damage-missing-reason-submit",
        json!({}),
    );
    assert_eq!(damage.status(), StatusCode::BAD_REQUEST);

    let missing_owner: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "damage-missing-owner-create",
        json!({
            "bill_type": "damage",
            "warehouse_id": source,
            "reason": "破损但未指定责任人",
            "lines": [{ "sku_id": sku, "quantity": "1", "direction": "out" }]
        }),
    );
    let missing_owner_submit = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", missing_owner.id),
        "damage-missing-owner-submit",
        json!({}),
    );
    assert_eq!(missing_owner_submit.status(), StatusCode::BAD_REQUEST);

    let same_transit = server.write_response(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "transfer-same-transit-create",
        json!({
            "bill_type": "transfer",
            "warehouse_id": source,
            "target_warehouse_id": target,
            "transit_warehouse_id": source,
            "lines": [{ "sku_id": sku, "quantity": "1" }]
        }),
    );
    assert_eq!(same_transit.status(), StatusCode::BAD_REQUEST);

    let damage: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "damage-create-0001",
        json!({
            "bill_type": "damage",
            "warehouse_id": source,
            "reason": "破损",
            "responsible_employee_id": responsible,
            "lines": [{ "sku_id": sku, "quantity": "1", "direction": "out" }]
        }),
    );
    approve(&server, &admin, &damage, "damage");
    let damaged = execute_lines(
        &server,
        &admin,
        &damage,
        "damage-execute-0001",
        json!([{ "detail_id": damage.details[0].id, "quantity": "1" }]),
    );
    assert_eq!(damaged.status, "closed");

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let balances: Vec<StockBalanceV2Dto> = runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(server.process.database.to_str().unwrap())
            .await
            .unwrap();
        let rows =
            sqlx::query("SELECT warehouse_id,qty,reserved_qty FROM stocks ORDER BY warehouse_id")
                .fetch_all(&pool)
                .await
                .unwrap();
        let result = rows
            .iter()
            .map(|row| {
                use sqlx::Row;
                StockBalanceV2Dto {
                    id: Uuid::now_v7(),
                    warehouse_id: row.get::<String, _>("warehouse_id").parse().unwrap(),
                    sku_id: sku,
                    batch_no: String::new(),
                    expire_date: None,
                    quantity: jxc_domain::Qty4::from_raw(row.get("qty")).to_string(),
                    reserved_quantity: "0.0000".into(),
                    available_quantity: String::new(),
                    average_cost: String::new(),
                    total_amount: String::new(),
                    version: 0,
                }
            })
            .collect();
        pool.close().await;
        result
    });
    assert_eq!(balances.len(), 2);
    let source_balance = balances
        .iter()
        .find(|balance| balance.warehouse_id == source)
        .unwrap();
    let target_balance = balances
        .iter()
        .find(|balance| balance.warehouse_id == target)
        .unwrap();
    assert_eq!(
        source_balance.quantity, "4.0000",
        "10 - 4 调拨 - 1 盘亏 - 1 报损"
    );
    assert_eq!(target_balance.quantity, "4.0000");
}

#[test]
fn purchase_short_close_retains_difference_and_blocks_later_receipts() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "PO-SHORT");
    let (_, sku) = create_sku(&server, &admin);
    let product: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "short-product-create",
        json!({ "sku": "PO-SHORT-P1", "name": "短交测试商品", "unit": "个" }),
    );
    server.write::<jxc_contracts::ProductSkuBindingDto>(
        &admin,
        Method::POST,
        "/api/v2/product-sku-bindings",
        "short-bind-1",
        json!({ "product_id": product.id, "sku_id": sku }),
    );
    let supplier: jxc_contracts::PartnerDto = server.write(
        &admin,
        Method::POST,
        "/api/partners",
        "short-supplier",
        json!({
            "kind": "supplier", "code": "PO-SHORT-SUP", "name": "短交供应商",
            "contact_name": null, "phone": null
        }),
    );
    let order: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        "/api/purchase-orders",
        "short-po-create",
        json!({
            "supplier_id": supplier.id,
            "warehouse_id": warehouse,
            "lines": [{ "product_id": product.id, "quantity": "10", "unit_price": "2.5" }]
        }),
    );
    let missing_reason = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/close-short", order.id),
        "short-close-draft-empty",
        json!({ "reason": "" }),
    );
    assert_eq!(missing_reason.status(), StatusCode::CONFLICT);

    let order: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/submit", order.id),
        "short-po-submit",
        json!({}),
    );
    let received: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/receive", order.id),
        "short-recv-4",
        json!({ "lines": [{ "line_id": order.lines[0].id, "quantity": "4" }] }),
    );
    assert_eq!(received.lines[0].remaining_quantity.to_string(), "6");
    assert_eq!(received.lines[0].remaining_base_quantity.to_string(), "6");

    let empty = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/close-short", order.id),
        "short-close-empty-reason",
        json!({ "reason": "   " }),
    );
    assert_eq!(empty.status(), StatusCode::BAD_REQUEST);

    let closed: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/close-short", order.id),
        "short-close-main-key",
        json!({ "reason": "供应商确认剩余 6 个不再补发" }),
    );
    assert_eq!(closed.status, "closed_short");
    assert_eq!(
        closed.close_reason.as_deref(),
        Some("供应商确认剩余 6 个不再补发")
    );
    assert_eq!(closed.closed_by, Some(login.user.id));
    assert!(closed.closed_at.is_some());
    assert_eq!(closed.lines[0].received_quantity.to_string(), "4");
    assert_eq!(closed.lines[0].remaining_quantity.to_string(), "6");

    let replay: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/close-short", order.id),
        "short-close-main-key",
        json!({ "reason": "幂等重放不应覆盖原因" }),
    );
    assert_eq!(replay.status, "closed_short");
    assert_eq!(replay.close_reason, closed.close_reason);
    assert_eq!(
        replay.closed_at.map(|at| at.timestamp_millis()),
        closed.closed_at.map(|at| at.timestamp_millis())
    );

    let blocked = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/receive", order.id),
        "short-recv-after-close",
        json!({ "lines": [{ "line_id": order.lines[0].id, "quantity": "1" }] }),
    );
    assert_eq!(blocked.status(), StatusCode::CONFLICT);

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let audit_count: i64 = runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(server.process.database.to_str().unwrap())
            .await
            .unwrap();
        let count = sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit_logs WHERE tenant_id=?1 \
             AND action='purchase_order.short_close' AND object_id=?2",
        )
        .bind(login.user.tenant_id.to_string())
        .bind(order.id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        pool.close().await;
        count
    });
    assert_eq!(audit_count, 1, "幂等重放不得重复写逐行差异审计");
}

#[test]
fn returns_require_source_and_respect_returnable_quantity() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "RETURN-A");
    let (_, sku) = create_sku(&server, &admin);

    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "return-receipt-create-0001",
        stock_bill_body(warehouse, sku, "10"),
    );
    let receipt = approve_and_execute(&server, &admin, &receipt, None, "return-receipt");

    let sale: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "return-sale-create-0001",
        json!({
            "bill_type": "sale_out",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "quantity": "6", "unit_price": "4" }]
        }),
    );
    approve(&server, &admin, &sale, "return-sale");
    let sale = execute_lines(
        &server,
        &admin,
        &sale,
        "return-sale-execute-0001",
        json!([{ "detail_id": sale.details[0].id, "quantity": "6" }]),
    );
    assert_eq!(sale.status, "closed");

    let missing_source: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "return-missing-source-0001",
        json!({
            "bill_type": "return_in",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "quantity": "1", "source_detail_id": sale.details[0].id }]
        }),
    );
    let missing_source_submit = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", missing_source.id),
        "return-missing-source-submit",
        json!({}),
    );
    assert_eq!(missing_source_submit.status(), StatusCode::BAD_REQUEST);

    let return_bill: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "return-in-create-0001",
        json!({
            "bill_type": "return_in",
            "warehouse_id": warehouse,
            "source_bill_id": sale.id,
            "lines": [{
                "sku_id": sku,
                "quantity": "2",
                "source_detail_id": sale.details[0].id
            }]
        }),
    );
    approve(&server, &admin, &return_bill, "return-in");
    let returned = execute_lines(
        &server,
        &admin,
        &return_bill,
        "return-in-execute-0001",
        json!([{ "detail_id": return_bill.details[0].id, "quantity": "2" }]),
    );
    assert_eq!(returned.status, "closed");
    assert_eq!(returned.details[0].cost_amount.as_deref(), Some("5.0000"));

    let over: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "return-over-create-0001",
        json!({
            "bill_type": "return_in",
            "warehouse_id": warehouse,
            "source_bill_id": sale.id,
            "lines": [{
                "sku_id": sku,
                "quantity": "5",
                "source_detail_id": sale.details[0].id
            }]
        }),
    );
    approve(&server, &admin, &over, "return-over");
    let over_execute = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", over.id),
        "return-over-execute-0001",
        json!({ "lines": [{ "detail_id": over.details[0].id, "quantity": "5" }] }),
    );
    assert_eq!(over_execute.status(), StatusCode::BAD_REQUEST);

    // Purchase return uses the original receipt cost and source detail.
    let purchase_return: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "return-out-create-0001",
        json!({
            "bill_type": "return_out",
            "warehouse_id": warehouse,
            "source_bill_id": receipt.id,
            "lines": [{
                "sku_id": sku,
                "quantity": "1",
                "source_detail_id": receipt.details[0].id
            }]
        }),
    );
    approve(&server, &admin, &purchase_return, "return-out");
    let purchase_returned = execute_lines(
        &server,
        &admin,
        &purchase_return,
        "return-out-execute-0001",
        json!([{ "detail_id": purchase_return.details[0].id, "quantity": "1" }]),
    );
    assert_eq!(purchase_returned.status, "closed");
    assert_eq!(
        purchase_returned.details[0].cost_amount.as_deref(),
        Some("2.5000")
    );
}

#[test]
fn legacy_orders_post_through_v2_ledger_and_trace_unified_bills() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "LEG-A");
    let (_, sku) = create_sku(&server, &admin);

    let product: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "legacy-product-create",
        json!({ "sku": "LEG-P1", "name": "旧流程商品", "unit": "个" }),
    );
    server.write::<jxc_contracts::ProductSkuBindingDto>(
        &admin,
        Method::POST,
        "/api/v2/product-sku-bindings",
        "legacy-bind-1",
        json!({ "product_id": product.id, "sku_id": sku }),
    );
    let supplier: jxc_contracts::PartnerDto = server.write(
        &admin,
        Method::POST,
        "/api/partners",
        "legacy-supplier",
        json!({
            "kind": "supplier", "code": "LEG-SUP", "name": "旧流程供应商",
            "contact_name": null, "phone": null
        }),
    );
    let order: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        "/api/purchase-orders",
        "legacy-po-create",
        json!({
            "supplier_id": supplier.id,
            "warehouse_id": warehouse,
            "lines": [{ "product_id": product.id, "quantity": "10", "unit_price": "2.5" }]
        }),
    );
    let order: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/submit", order.id),
        "legacy-po-submit",
        json!({}),
    );
    assert_eq!(order.status, "submitted");

    let receive_body = json!({ "lines": [{ "line_id": order.lines[0].id, "quantity": "4" }] });
    let received: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/receive", order.id),
        "legacy-recv-1",
        receive_body.clone(),
    );
    assert_eq!(received.status, "partially_received");
    let received: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/receive", order.id),
        "legacy-recv-2",
        json!({ "lines": [{ "line_id": order.lines[0].id, "quantity": "6" }] }),
    );
    assert_eq!(received.status, "completed");

    // The v2 batch ledger now owns the legacy receipt quantities and costs.
    let balances: Vec<jxc_contracts::StockBalanceV2Dto> =
        decode(server.get_response(&admin, &format!("/api/v2/stocks?sku_id={sku}")));
    assert_eq!(balances.len(), 1);
    assert_eq!(balances[0].quantity, "10.0000");
    assert_eq!(balances[0].total_amount, "25.0000");

    // One unified bill per legacy order, accumulating both receipts.
    let page: jxc_contracts::Page<jxc_contracts::StockBillListItemDto> =
        decode(server.get_response(
            &admin,
            &format!("/api/stock-bills?legacy_order_id={}", order.id),
        ));
    assert_eq!(page.total, 1);
    let item = &page.items[0];
    assert_eq!(item.bill_type, "purchase_in");
    assert_eq!(item.status, "closed");
    assert_eq!(item.detail_count, 1);
    assert_eq!(item.total_cost_amount, "25.0000");
    assert_eq!(item.source_doc_no.as_deref(), Some(order.order_no.as_str()));
    let bill: StockBillDto =
        decode(server.get_response(&admin, &format!("/api/stock-bills/{}", item.id)));
    assert_eq!(bill.legacy_order_id, Some(order.id));
    assert_eq!(bill.details[0].executed_quantity, "10.0000");

    // Replaying the first receipt must not add flows or change the bill.
    let replay: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/receive", order.id),
        "legacy-recv-1",
        receive_body,
    );
    assert_eq!(replay.id, order.id);
    let flows: Vec<jxc_contracts::StockFlowV2Dto> =
        decode(server.get_response(&admin, &format!("/api/v2/stock-flows?sku_id={sku}")));
    assert_eq!(flows.len(), 2, "重放收货不得新增库存流水");

    // A legacy product without a SKU binding fails safely with 400.
    let unbound: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "legacy-product-unbound",
        json!({ "sku": "LEG-P2", "name": "未绑定商品", "unit": "个" }),
    );
    let unbound_order: jxc_contracts::PurchaseOrderDto = server.write(
        &admin,
        Method::POST,
        "/api/purchase-orders",
        "legacy-po-unbound-create",
        json!({
            "supplier_id": supplier.id,
            "warehouse_id": warehouse,
            "lines": [{ "product_id": unbound.id, "quantity": "1", "unit_price": "1" }]
        }),
    );
    server.write::<jxc_contracts::PurchaseOrderDto>(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/submit", unbound_order.id),
        "legacy-po-unbound-submit",
        json!({}),
    );
    let unbound_receive = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/purchase-orders/{}/receive", unbound_order.id),
        "legacy-po-unbound-receive",
        json!({ "lines": [{ "line_id": unbound_order.lines[0].id, "quantity": "1" }] }),
    );
    assert_eq!(unbound_receive.status(), StatusCode::BAD_REQUEST);

    // Legacy sales shipment also routes through the v2 ledger.
    let customer: jxc_contracts::PartnerDto = server.write(
        &admin,
        Method::POST,
        "/api/partners",
        "legacy-customer",
        json!({
            "kind": "customer", "code": "LEG-CUS", "name": "旧流程客户",
            "contact_name": null, "phone": null
        }),
    );
    let sales: jxc_contracts::SalesOrderDto = server.write(
        &admin,
        Method::POST,
        "/api/sales-orders",
        "legacy-so-create",
        json!({
            "customer_id": customer.id,
            "warehouse_id": warehouse,
            "lines": [{ "product_id": product.id, "quantity": "10", "unit_price": "4" }]
        }),
    );
    let sales: jxc_contracts::SalesOrderDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/sales-orders/{}/submit", sales.id),
        "legacy-so-submit",
        json!({}),
    );
    let shipped: jxc_contracts::SalesOrderDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/sales-orders/{}/ship", sales.id),
        "legacy-so-ship-1",
        json!({ "lines": [{ "line_id": sales.lines[0].id, "quantity": "3" }] }),
    );
    assert_eq!(shipped.status, "partially_shipped");
    let balances: Vec<jxc_contracts::StockBalanceV2Dto> =
        decode(server.get_response(&admin, &format!("/api/v2/stocks?sku_id={sku}")));
    assert_eq!(balances[0].quantity, "7.0000");
    let page: jxc_contracts::Page<jxc_contracts::StockBillListItemDto> =
        decode(server.get_response(
            &admin,
            &format!("/api/stock-bills?legacy_order_id={}", sales.id),
        ));
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].bill_type, "sale_out");
    assert_eq!(page.items[0].status, "executing");
    let sale_bill: StockBillDto =
        decode(server.get_response(&admin, &format!("/api/stock-bills/{}", page.items[0].id)));
    assert_eq!(sale_bill.details[0].executed_quantity, "3.0000");

    // CSV export reuses the same permission-filtered list.
    let export = server.get_response(&admin, "/api/stock-bills/export");
    assert!(export.status().is_success());
    let csv = export.text().unwrap();
    assert!(csv.contains("purchase_in"));
    assert!(csv.contains("sale_out"));
    assert!(csv.contains(&order.order_no));
    assert!(csv.contains(&sales.order_no));
}

#[test]
fn in_transit_transfer_supports_partial_receipt_and_shortage_writeoff() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let source = create_warehouse(&server, &admin, "TRANSIT-SRC");
    let transit = create_warehouse(&server, &admin, "TRANSIT-WAY");
    let target = create_warehouse(&server, &admin, "TRANSIT-DST");
    let (_, sku) = create_sku(&server, &admin);
    server.write::<jxc_contracts::SystemSettingDto>(
        &admin,
        Method::PUT,
        "/api/settings/transfer.transit_warehouse_id",
        "default-transit-setting",
        json!({
            "setting_key": "transfer.transit_warehouse_id",
            "value": transit,
            "description": "默认在途仓"
        }),
    );

    let receipt = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "transit-receipt-create",
        stock_bill_body(source, sku, "10"),
    );
    approve_and_execute(&server, &admin, &receipt, None, "transit-receipt");

    let transfer: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "transit-transfer-create",
        json!({
            "bill_type": "transfer",
            "warehouse_id": source,
            "target_warehouse_id": target,
            "lines": [{ "sku_id": sku, "quantity": "6", "unit_price": "2.5" }]
        }),
    );
    assert_eq!(transfer.transit_warehouse_id, Some(transit));
    approve(&server, &admin, &transfer, "transit-transfer");

    // No shipment exists yet, so an empty arrival must not close the bill.
    let early_arrival = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/receive-transit", transfer.id),
        "transit-receive-before-ship",
        json!({ "lines": [], "shortage": false }),
    );
    assert_eq!(early_arrival.status(), StatusCode::CONFLICT);

    let shipped = execute_lines(
        &server,
        &admin,
        &transfer,
        "transit-ship",
        json!([{ "detail_id": transfer.details[0].id, "quantity": "6" }]),
    );
    assert_eq!(shipped.status, "executing", "发货后仍需到货确认");
    assert_eq!(shipped.details[0].executed_quantity, "6.0000");

    let over_receipt = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/receive-transit", transfer.id),
        "transit-receive-over",
        json!({
            "lines": [{ "detail_id": transfer.details[0].id, "quantity": "7" }],
            "shortage": false
        }),
    );
    assert_eq!(over_receipt.status(), StatusCode::BAD_REQUEST);
    let foreign_detail = Uuid::now_v7();
    let wrong_detail = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/receive-transit", transfer.id),
        "transit-receive-foreign-detail",
        json!({
            "lines": [{ "detail_id": foreign_detail, "quantity": "1" }],
            "shortage": false
        }),
    );
    assert_eq!(wrong_detail.status(), StatusCode::BAD_REQUEST);
    let zero_arrival = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/receive-transit", transfer.id),
        "transit-receive-zero",
        json!({
            "lines": [{ "detail_id": transfer.details[0].id, "quantity": "0" }],
            "shortage": false
        }),
    );
    assert_eq!(zero_arrival.status(), StatusCode::BAD_REQUEST);
    let duplicate_arrival = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/receive-transit", transfer.id),
        "transit-receive-duplicate-lines",
        json!({
            "lines": [
                { "detail_id": transfer.details[0].id, "quantity": "1" },
                { "detail_id": transfer.details[0].id, "quantity": "1" }
            ],
            "shortage": false
        }),
    );
    assert_eq!(duplicate_arrival.status(), StatusCode::BAD_REQUEST);

    let balances = |warehouse: Uuid| -> Vec<jxc_contracts::StockBalanceV2Dto> {
        let rows: Vec<jxc_contracts::StockBalanceV2Dto> =
            decode(server.get_response(&admin, &format!("/api/v2/stocks?sku_id={sku}")));
        rows.into_iter()
            .filter(|row| row.warehouse_id == warehouse)
            .collect()
    };
    assert_eq!(balances(source)[0].quantity, "4.0000");
    assert_eq!(balances(transit)[0].quantity, "6.0000");
    assert!(balances(target).is_empty());

    let receive = |key: &str, quantity: &str, shortage: bool| {
        eprintln!("transit receive key={key} qty={quantity} shortage={shortage}");
        server.write::<StockBillDto>(
            &admin,
            Method::POST,
            &format!("/api/stock-bills/{}/receive-transit", transfer.id),
            key,
            json!({
                "lines": [{ "detail_id": transfer.details[0].id, "quantity": quantity }],
                "shortage": shortage
            }),
        )
    };
    let first = receive("transit-receive-1", "4", false);
    assert_eq!(first.status, "executing");
    assert_eq!(balances(transit)[0].quantity, "2.0000");
    assert_eq!(balances(target)[0].quantity, "4.0000");

    // Replaying the same arrival key must not post the receipt twice.
    let replay = receive("transit-receive-1", "4", false);
    assert_eq!(replay.version, first.version);
    assert_eq!(balances(target)[0].quantity, "4.0000");

    let closed = receive("transit-receive-2", "1", true);
    assert_eq!(closed.status, "closed", "剩余 1 件作为在途损耗核销");
    let final_replay = receive("transit-receive-2", "1", true);
    assert_eq!(final_replay.version, closed.version);
    assert_eq!(final_replay.status, "closed");
    let new_key_after_close = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/receive-transit", transfer.id),
        "transit-receive-after-close-new-key",
        json!({ "lines": [], "shortage": false }),
    );
    assert_eq!(new_key_after_close.status(), StatusCode::CONFLICT);
    assert_eq!(balances(transit)[0].quantity, "0.0000");
    assert_eq!(balances(target)[0].quantity, "5.0000");
    assert_eq!(balances(target)[0].total_amount, "12.5000");
    let flows: Vec<jxc_contracts::StockFlowV2Dto> =
        decode(server.get_response(&admin, &format!("/api/v2/stock-flows?sku_id={sku}")));
    assert!(
        flows
            .iter()
            .any(|flow| flow.movement_type == "transfer_shortage")
    );
}

#[test]
fn expired_batch_requires_audited_release_and_open_count_freezes_stock() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let tenant_id = login.user.tenant_id;
    let warehouse = create_warehouse(&server, &admin, "EXP-FREEZE");
    let (_, sku) = create_sku(&server, &admin);

    // Record a future expiry on the receipt, then age the stock row directly
    // to simulate time passing without weakening the "no past-dated inbound"
    // invariant shared by SQLite and PostgreSQL.
    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "expiry-receipt-create",
        json!({
            "bill_type": "purchase_in",
            "warehouse_id": warehouse,
            "lines": [{
                "sku_id": sku, "batch_no": "OLD-BATCH",
                "expire_date": "2099-01-01",
                "quantity": "5", "unit_price": "2"
            }]
        }),
    );
    assert_eq!(
        receipt.details[0].expire_date.map(|date| date.to_string()),
        Some("2099-01-01".to_string())
    );
    approve_and_execute(&server, &admin, &receipt, None, "expiry-receipt");

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let pool = runtime
        .block_on(sqlx::SqlitePool::connect(
            server.process.database.to_str().unwrap(),
        ))
        .unwrap();
    runtime.block_on(async {
        sqlx::query("UPDATE stocks SET expire_date='2020-01-01' WHERE tenant_id=?1 AND sku_id=?2")
            .bind(tenant_id.to_string())
            .bind(sku.to_string())
            .execute(&pool)
            .await
            .unwrap();
    });
    // The stock row now represents a batch that has aged past its expiry.
    let expiring: Vec<jxc_contracts::ExpiringStockV2Dto> =
        decode(server.get_response(&admin, "/api/v2/stocks/expiring?days=30"));
    assert_eq!(expiring.len(), 1);
    assert!(expiring[0].days_remaining < 0);
    assert_eq!(expiring[0].batch_no, "OLD-BATCH");
    assert_eq!(expiring[0].expire_date.to_string(), "2020-01-01");

    let sale: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "expiry-sale-create",
        json!({
            "bill_type": "sale_out",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "OLD-BATCH", "quantity": "1", "unit_price": "4" }]
        }),
    );
    approve(&server, &admin, &sale, "expiry-sale");
    let blocked = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", sale.id),
        "expiry-sale-blocked",
        json!({ "lines": [{ "detail_id": sale.details[0].id, "quantity": "1" }] }),
    );
    assert_eq!(blocked.status(), StatusCode::BAD_REQUEST);

    let no_reason = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", sale.id),
        "expiry-sale-no-reason",
        json!({
            "lines": [{ "detail_id": sale.details[0].id, "quantity": "1" }],
            "release_expired": true
        }),
    );
    assert_eq!(no_reason.status(), StatusCode::BAD_REQUEST);

    // An open count freezes the row against all other bills.
    let count: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "freeze-count-create",
        json!({
            "bill_type": "check",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "OLD-BATCH", "quantity": "0" }]
        }),
    );
    assert_eq!(count.details[0].quantity, "5.0000");
    assert_eq!(
        count.details[0].expire_date.map(|date| date.to_string()),
        Some("2020-01-01".to_string()),
        "盘点快照应继承批次效期，避免盘盈/盘亏过账丢失效期"
    );
    approve(&server, &admin, &count, "freeze-count");
    let frozen = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", sale.id),
        "expiry-sale-frozen",
        json!({
            "lines": [{ "detail_id": sale.details[0].id, "quantity": "1" }],
            "release_expired": true,
            "release_reason": "临期促销，负责人已批准"
        }),
    );
    assert_eq!(frozen.status(), StatusCode::CONFLICT);

    // Closing the zero-difference count removes the freeze; authorized
    // expiry release then succeeds and writes an immutable audit record.
    let counted = execute_lines(
        &server,
        &admin,
        &count,
        "freeze-count-execute",
        json!([{ "detail_id": count.details[0].id, "quantity": "5" }]),
    );
    assert_eq!(counted.status, "closed");

    let released: StockBillDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", sale.id),
        "expiry-sale-released",
        json!({
            "lines": [{ "detail_id": sale.details[0].id, "quantity": "1" }],
            "release_expired": true,
            "release_reason": "临期促销，负责人已批准"
        }),
    );
    assert_eq!(released.status, "closed");
    let replay_release = server.write::<StockBillDto>(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", sale.id),
        "expiry-sale-released",
        json!({
            "lines": [{ "detail_id": sale.details[0].id, "quantity": "1" }],
            "release_expired": true,
            "release_reason": "临期促销，负责人已批准"
        }),
    );
    assert_eq!(replay_release.version, released.version);
    let audit_count: i64 = runtime.block_on(async {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit_logs \
                 WHERE tenant_id=?1 AND action='stock.expired_release' AND object_id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(sale.id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap()
    });
    assert_eq!(audit_count, 1);

    let audits: jxc_contracts::Page<jxc_contracts::ExpiredReleaseAuditDto> =
        decode(server.get_response(
            &admin,
            "/api/v2/stocks/expired-release-audits?limit=20&offset=0",
        ));
    assert_eq!(audits.total, 1);
    assert_eq!(audits.items.len(), 1);
    assert_eq!(audits.items[0].bill_id, sale.id);
    assert_eq!(audits.items[0].bill_no, sale.bill_no);
    assert_eq!(audits.items[0].reason, "临期促销，负责人已批准");
    assert_eq!(audits.items[0].warehouse_id, Some(warehouse));
    assert_eq!(
        audits.items[0].operator_user_id,
        Some(login.user.id),
        "审计列表应关联实际操作人"
    );
    let filtered: jxc_contracts::Page<jxc_contracts::ExpiredReleaseAuditDto> =
        decode(server.get_response(
            &admin,
            &format!(
                "/api/v2/stocks/expired-release-audits?warehouse_id={warehouse}&limit=20&offset=0"
            ),
        ));
    assert_eq!(filtered.total, 1);
    let other_warehouse = create_warehouse(&server, &admin, "EXP-AUDIT-OTHER");
    let excluded: jxc_contracts::Page<jxc_contracts::ExpiredReleaseAuditDto> =
        decode(server.get_response(
            &admin,
            &format!(
                "/api/v2/stocks/expired-release-audits?warehouse_id={other_warehouse}&limit=20&offset=0"
            ),
        ));
    assert_eq!(excluded.total, 0);

    // A user without any warehouse grant must not see expiring batch rows.
    let password_hash: String = runtime.block_on(async {
        sqlx::query_scalar("SELECT password_hash FROM users WHERE username='admin'")
            .fetch_one(&pool)
            .await
            .unwrap()
    });
    let viewer = Uuid::now_v7();
    runtime.block_on(async {
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES (?1,?2,'expiry-viewer',?3,'无仓授权用户','sales',1)",
        )
        .bind(viewer.to_string())
        .bind(tenant_id.to_string())
        .bind(&password_hash)
        .execute(&pool)
        .await
        .unwrap();
    });
    let viewer_client = server.client();
    server.login(&viewer_client, "expiry-viewer");
    let hidden: Vec<jxc_contracts::ExpiringStockV2Dto> =
        decode(server.get_response(&viewer_client, "/api/v2/stocks/expiring?days=30"));
    assert!(hidden.is_empty());
    let hidden_audits: jxc_contracts::Page<jxc_contracts::ExpiredReleaseAuditDto> =
        decode(server.get_response(
            &viewer_client,
            "/api/v2/stocks/expired-release-audits?limit=20&offset=0",
        ));
    assert_eq!(hidden_audits.total, 0);
    assert!(hidden_audits.items.is_empty());
    let forbidden = server.get_response(
        &viewer_client,
        &format!(
            "/api/v2/stocks/expired-release-audits?warehouse_id={warehouse}&limit=20&offset=0"
        ),
    );
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    create_scoped_user(
        &server,
        tenant_id,
        "expiry-auditor",
        "sales",
        &[(warehouse, true, false)],
    );
    let auditor_client = server.client();
    server.login(&auditor_client, "expiry-auditor");
    let scoped: jxc_contracts::Page<jxc_contracts::ExpiredReleaseAuditDto> =
        decode(server.get_response(
            &auditor_client,
            "/api/v2/stocks/expired-release-audits?limit=20&offset=0",
        ));
    assert_eq!(scoped.total, 1, "只读仓库授权应能查询本仓放行审计");
    runtime.block_on(pool.close());
}

fn create_scoped_user(
    server: &TestServer,
    tenant_id: Uuid,
    username: &str,
    role: &str,
    grants: &[(Uuid, bool, bool)],
) -> Uuid {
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
             VALUES (?1,?2,?3,?4,?5,?6,1)",
        )
        .bind(user_id.to_string())
        .bind(tenant_id.to_string())
        .bind(username)
        .bind(&password_hash)
        .bind(username)
        .bind(role)
        .execute(&pool)
        .await
        .unwrap();
        for (warehouse_id, can_read, can_write) in grants {
            sqlx::query(
                "INSERT INTO warehouse_scope \
                 (id,tenant_id,subject_type,subject_id,warehouse_id,can_read,can_write,created_at) \
                 VALUES (?1,?2,'user',?3,?4,?5,?6,?7)",
            )
            .bind(Uuid::now_v7().to_string())
            .bind(tenant_id.to_string())
            .bind(user_id.to_string())
            .bind(warehouse_id.to_string())
            .bind(if *can_read { 1_i64 } else { 0 })
            .bind(if *can_write { 1_i64 } else { 0 })
            .bind(chrono::Utc::now().to_rfc3339())
            .execute(&pool)
            .await
            .unwrap();
        }
        pool.close().await;
    });
    user_id
}

#[test]
fn external_mappings_http_permissions_idempotency_and_lookup() {
    use jxc_contracts::{ExternalMappingDto, Page};

    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let (goods_id, sku_id) = create_sku(&server, &admin);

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
    runtime.block_on(async {
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES (?1,?2,'mapping-sales',?3,'映射销售员','sales',1)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(login.user.tenant_id.to_string())
        .bind(&password_hash)
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });
    let sales = server.client();
    server.login(&sales, "mapping-sales");

    let path = "/api/v2/external-mappings";
    let body = json!({
        "entity_type": "sku",
        "source_system": "shopify",
        "source_code": "SKU-EXT-001",
        "target_id": sku_id
    });
    let forbidden = server.write_response(
        &sales,
        Method::POST,
        path,
        "mapping-sales-bind-001",
        body.clone(),
    );
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    let missing_key = admin
        .post(format!("{}{path}", server.base))
        .json(&body)
        .send()
        .unwrap();
    assert_eq!(missing_key.status(), StatusCode::BAD_REQUEST);

    let created: ExternalMappingDto = server.write(
        &admin,
        Method::POST,
        path,
        "mapping-http-bind-001",
        body.clone(),
    );
    assert_eq!(created.entity_type, "sku");
    assert_eq!(created.match_type, "manual");
    assert_eq!(created.confidence, "1.0000");
    assert_eq!(created.target_id, sku_id);

    let replay: ExternalMappingDto = server.write(
        &admin,
        Method::POST,
        path,
        "mapping-http-bind-001",
        body.clone(),
    );
    assert_eq!(replay.id, created.id);

    let looked_up: ExternalMappingDto = decode(server.get_response(
        &sales,
        "/api/v2/external-mappings/source?entity_type=sku&source_system=shopify&source_code=SKU-EXT-001",
    ));
    assert_eq!(looked_up.id, created.id);
    let by_id: ExternalMappingDto =
        decode(server.get_response(&sales, &format!("{path}/{}", created.id)));
    assert_eq!(by_id.id, created.id);
    let listed: Page<ExternalMappingDto> = decode(server.get_response(
        &sales,
        "/api/v2/external-mappings?entity_type=sku&source_system=shopify&target_id=",
    ));
    assert_eq!(
        listed.total, 1,
        "空 target_id 应被视为未提供而不是无效 UUID"
    );

    let conflict = server.write_response(
        &admin,
        Method::POST,
        path,
        "mapping-http-bind-002",
        json!({
            "entity_type": "sku",
            "source_system": "shopify",
            "source_code": "SKU-EXT-001",
            "target_id": goods_id,
            "match_type": "scored",
            "confidence": "0.8000"
        }),
    );
    assert_eq!(conflict.status(), StatusCode::CONFLICT);

    let invalid_confidence = server.write_response(
        &admin,
        Method::POST,
        path,
        "mapping-http-bind-003",
        json!({
            "entity_type": "goods",
            "source_system": "shopify",
            "source_code": "GOODS-EXT-001",
            "target_id": goods_id,
            "match_type": "scored",
            "confidence": "0.90001"
        }),
    );
    assert_eq!(invalid_confidence.status(), StatusCode::BAD_REQUEST);

    let missing_target = server.write_response(
        &admin,
        Method::POST,
        path,
        "mapping-http-bind-004",
        json!({
            "entity_type": "goods",
            "source_system": "shopify",
            "source_code": "GOODS-EXT-404",
            "target_id": Uuid::now_v7()
        }),
    );
    assert_eq!(missing_target.status(), StatusCode::NOT_FOUND);

    let unbound: jxc_contracts::UnbindExternalMappingResponse = server.write(
        &admin,
        Method::DELETE,
        &format!("{path}/{}", created.id),
        "mapping-http-unbind-001",
        Value::Null,
    );
    assert!(unbound.unbound);
    let replay_unbind: jxc_contracts::UnbindExternalMappingResponse = server.write(
        &admin,
        Method::DELETE,
        &format!("{path}/{}", created.id),
        "mapping-http-unbind-001",
        Value::Null,
    );
    assert!(replay_unbind.unbound);
    let missing_after_delete = server.get_response(&admin, &format!("{path}/{}", created.id));
    assert_eq!(missing_after_delete.status(), StatusCode::NOT_FOUND);
}

#[test]
fn expired_release_requires_inventory_role() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "EXP-ROLE");
    let (_, sku) = create_sku(&server, &admin);

    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "role-expiry-receipt-create",
        json!({
            "bill_type": "purchase_in",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "ROLE-EXP", "quantity": "5", "unit_price": "2" }]
        }),
    );
    approve_and_execute(&server, &admin, &receipt, None, "role-expiry-receipt");

    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(server.process.database.to_str().unwrap())
            .await
            .unwrap();
        sqlx::query("UPDATE stocks SET expire_date='2020-01-01' WHERE tenant_id=?1 AND sku_id=?2")
            .bind(login.user.tenant_id.to_string())
            .bind(sku.to_string())
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    });

    create_scoped_user(
        &server,
        login.user.tenant_id,
        "expiry-sales",
        "sales",
        &[(warehouse, true, true)],
    );
    let sales = server.client();
    server.login(&sales, "expiry-sales");

    let sale: StockBillDto = server.write(
        &sales,
        Method::POST,
        "/api/stock-bills",
        "role-expiry-sale-create",
        json!({
            "bill_type": "sale_out",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "ROLE-EXP", "quantity": "1", "unit_price": "4" }]
        }),
    );
    approve(&server, &sales, &sale, "role-expiry-sale");

    // Sales may sell from an authorized warehouse, but may not self-approve
    // an expired-batch release even with a reason.
    let denied = server.write_response(
        &sales,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", sale.id),
        "role-expiry-sale-release",
        json!({
            "lines": [{ "detail_id": sale.details[0].id, "quantity": "1" }],
            "release_expired": true,
            "release_reason": "销售自行放行"
        }),
    );
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);

    let detail: StockBillDto =
        decode(server.get_response(&admin, &format!("/api/stock-bills/{}", sale.id)));
    assert_eq!(detail.status, "approved");
    assert_eq!(detail.details[0].executed_quantity, "0.0000");
}

#[test]
fn in_transit_ship_needs_only_source_and_transit_write() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let source = create_warehouse(&server, &admin, "SHIP-SRC");
    let transit = create_warehouse(&server, &admin, "SHIP-WAY");
    let target = create_warehouse(&server, &admin, "SHIP-DST");
    let (_, sku) = create_sku(&server, &admin);

    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "ship-receipt-create",
        stock_bill_body(source, sku, "10"),
    );
    approve_and_execute(&server, &admin, &receipt, None, "ship-receipt");

    create_scoped_user(
        &server,
        login.user.tenant_id,
        "ship-keeper",
        "warehouse",
        &[
            (source, true, true),
            (transit, true, true),
            (target, true, false),
        ],
    );
    let keeper = server.client();
    server.login(&keeper, "ship-keeper");

    let transfer: StockBillDto = server.write(
        &keeper,
        Method::POST,
        "/api/stock-bills",
        "ship-transfer-create",
        json!({
            "bill_type": "transfer",
            "warehouse_id": source,
            "target_warehouse_id": target,
            "transit_warehouse_id": transit,
            "lines": [{ "sku_id": sku, "quantity": "6" }]
        }),
    );
    assert_eq!(transfer.transit_warehouse_id, Some(transit));
    approve(&server, &keeper, &transfer, "ship-transfer");

    // The source keeper can ship into the transit warehouse without any
    // target-warehouse grant; target permission is checked at arrival.
    let shipped = execute_lines(
        &server,
        &keeper,
        &transfer,
        "ship-transfer-execute",
        json!([{ "detail_id": transfer.details[0].id, "quantity": "6" }]),
    );
    assert_eq!(shipped.status, "executing");
    let visible: StockBillDto =
        decode(server.get_response(&keeper, &format!("/api/stock-bills/{}", transfer.id)));
    assert_eq!(visible.status, "executing");

    let denied = server.write_response(
        &keeper,
        Method::POST,
        &format!("/api/stock-bills/{}/receive-transit", transfer.id),
        "ship-transfer-receive-denied",
        json!({
            "lines": [{ "detail_id": transfer.details[0].id, "quantity": "6" }],
            "shortage": false
        }),
    );
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);

    let rows: Vec<jxc_contracts::StockBalanceV2Dto> =
        decode(server.get_response(&admin, &format!("/api/v2/stocks?sku_id={sku}")));
    let quantity = |warehouse: Uuid| -> String {
        rows.iter()
            .find(|row| row.warehouse_id == warehouse)
            .map(|row| row.quantity.clone())
            .unwrap_or_else(|| "0.0000".into())
    };
    assert_eq!(quantity(source), "4.0000");
    assert_eq!(quantity(transit), "6.0000");
    assert_eq!(quantity(target), "0.0000");
}

#[test]
fn transit_can_write_off_an_entire_unreceived_shipment() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let source = create_warehouse(&server, &admin, "LOSS-SRC");
    let transit = create_warehouse(&server, &admin, "LOSS-WAY");
    let target = create_warehouse(&server, &admin, "LOSS-DST");
    let (_, sku) = create_sku(&server, &admin);
    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "loss-receipt-create",
        stock_bill_body(source, sku, "3"),
    );
    approve_and_execute(&server, &admin, &receipt, None, "loss-receipt");

    let transfer: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "loss-transfer-create",
        json!({
            "bill_type": "transfer",
            "warehouse_id": source,
            "target_warehouse_id": target,
            "transit_warehouse_id": transit,
            "lines": [{ "sku_id": sku, "quantity": "3", "unit_price": "2.5" }]
        }),
    );
    approve(&server, &admin, &transfer, "loss-transfer");
    execute_lines(
        &server,
        &admin,
        &transfer,
        "loss-ship",
        json!([{ "detail_id": transfer.details[0].id, "quantity": "3" }]),
    );
    let closed = server.write::<StockBillDto>(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/receive-transit", transfer.id),
        "loss-writeoff-all",
        json!({ "lines": [], "shortage": true }),
    );
    assert_eq!(closed.status, "closed");

    let rows: Vec<jxc_contracts::StockBalanceV2Dto> =
        decode(server.get_response(&admin, &format!("/api/v2/stocks?sku_id={sku}")));
    let quantity = |warehouse: Uuid| -> String {
        rows.iter()
            .find(|row| row.warehouse_id == warehouse)
            .map(|row| row.quantity.clone())
            .unwrap_or_else(|| "0.0000".into())
    };
    assert_eq!(quantity(source), "0.0000");
    assert_eq!(quantity(transit), "0.0000");
    assert_eq!(quantity(target), "0.0000");
    let flows: Vec<jxc_contracts::StockFlowV2Dto> =
        decode(server.get_response(&admin, &format!("/api/v2/stock-flows?sku_id={sku}")));
    let shortage = flows
        .iter()
        .find(|flow| flow.movement_type == "transfer_shortage")
        .expect("整单未到也必须留下在途损耗流水");
    assert_eq!(shortage.quantity, "3.0000");
    assert_eq!(shortage.quantity_after, "0.0000");
}

#[test]
fn count_freeze_is_batch_specific_and_void_releases_it() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "FREEZE-BATCH");
    let (_, sku) = create_sku(&server, &admin);

    for (key, batch, quantity) in [("A", "FREEZE-A", "4"), ("B", "FREEZE-B", "3")] {
        let receipt: StockBillDto = server.write(
            &admin,
            Method::POST,
            "/api/stock-bills",
            &format!("freeze-batch-receipt-{key}-create"),
            json!({
                "bill_type": "purchase_in",
                "warehouse_id": warehouse,
                "lines": [{ "sku_id": sku, "batch_no": batch, "quantity": quantity, "unit_price": "1" }]
            }),
        );
        approve_and_execute(
            &server,
            &admin,
            &receipt,
            None,
            &format!("freeze-batch-receipt-{key}"),
        );
    }

    let count: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "freeze-batch-count-create",
        json!({
            "bill_type": "check",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "FREEZE-A", "quantity": "0" }]
        }),
    );
    server.write::<StockBillDto>(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", count.id),
        "freeze-batch-count-submit",
        json!({}),
    );

    let sale_body = |batch: &str, key: &str| {
        let sale: StockBillDto = server.write(
            &admin,
            Method::POST,
            "/api/stock-bills",
            &format!("freeze-batch-sale-{key}-create"),
            json!({
                "bill_type": "sale_out",
                "warehouse_id": warehouse,
                "lines": [{ "sku_id": sku, "batch_no": batch, "quantity": "1", "unit_price": "2" }]
            }),
        );
        approve(&server, &admin, &sale, &format!("freeze-batch-sale-{key}"));
        server.write_response(
            &admin,
            Method::POST,
            &format!("/api/stock-bills/{}/execute", sale.id),
            &format!("freeze-batch-sale-{key}-execute"),
            json!({ "lines": [{ "detail_id": sale.details[0].id, "quantity": "1" }] }),
        )
    };
    assert_eq!(sale_body("FREEZE-A", "a").status(), StatusCode::CONFLICT);
    let other_batch = sale_body("FREEZE-B", "b");
    assert!(other_batch.status().is_success(), "其他批次不应被冻结");

    // Voiding the open count removes the freeze even before it is executed.
    let voided: StockBillDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/void", count.id),
        "freeze-batch-count-void",
        json!({}),
    );
    assert_eq!(voided.status, "void");
    let retry: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "freeze-batch-sale-a-retry-create",
        json!({
            "bill_type": "sale_out",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "FREEZE-A", "quantity": "1", "unit_price": "2" }]
        }),
    );
    approve(&server, &admin, &retry, "freeze-batch-sale-a-retry");
    let executed = execute_lines(
        &server,
        &admin,
        &retry,
        "freeze-batch-sale-a-retry-execute",
        json!([{ "detail_id": retry.details[0].id, "quantity": "1" }]),
    );
    assert_eq!(executed.status, "closed");
}

#[test]
fn concurrent_receipts_cannot_over_receive_the_same_transit_balance() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let source = create_warehouse(&server, &admin, "RACE-SRC");
    let transit = create_warehouse(&server, &admin, "RACE-WAY");
    let target = create_warehouse(&server, &admin, "RACE-DST");
    let (_, sku) = create_sku(&server, &admin);
    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "race-receipt-create",
        stock_bill_body(source, sku, "5"),
    );
    approve_and_execute(&server, &admin, &receipt, None, "race-receipt");
    let transfer: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "race-transfer-create",
        json!({
            "bill_type": "transfer",
            "warehouse_id": source,
            "target_warehouse_id": target,
            "transit_warehouse_id": transit,
            "lines": [{ "sku_id": sku, "quantity": "5" }]
        }),
    );
    approve(&server, &admin, &transfer, "race-transfer");
    execute_lines(
        &server,
        &admin,
        &transfer,
        "race-ship",
        json!([{ "detail_id": transfer.details[0].id, "quantity": "5" }]),
    );

    let barrier = Arc::new(std::sync::Barrier::new(2));
    let mut handles = Vec::new();
    for key in ["race-receive-a", "race-receive-b"] {
        let client = admin.clone();
        let base = server.base.clone();
        let barrier = Arc::clone(&barrier);
        let bill_id = transfer.id;
        let detail_id = transfer.details[0].id;
        handles.push(thread::spawn(move || {
            barrier.wait();
            client
                .post(format!("{base}/api/stock-bills/{bill_id}/receive-transit"))
                .header("Idempotency-Key", key)
                .json(&json!({
                    "lines": [{ "detail_id": detail_id, "quantity": "5" }],
                    "shortage": false
                }))
                .send()
                .unwrap()
                .status()
        }));
    }
    let statuses: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    let successes = statuses.iter().filter(|status| status.is_success()).count();
    assert_eq!(successes, 1, "两个到货请求只能有一个成功: {statuses:?}");

    let rows: Vec<jxc_contracts::StockBalanceV2Dto> =
        decode(server.get_response(&admin, &format!("/api/v2/stocks?sku_id={sku}")));
    let quantity = |warehouse: Uuid| -> String {
        rows.iter()
            .find(|row| row.warehouse_id == warehouse)
            .map(|row| row.quantity.clone())
            .unwrap_or_else(|| "0.0000".into())
    };
    assert_eq!(quantity(transit), "0.0000");
    assert_eq!(quantity(target), "5.0000");
}

#[test]
fn stock_reconciliation_is_scoped_and_read_only() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let tenant_id = login.user.tenant_id;
    let warehouse = create_warehouse(&server, &admin, "RECON-HTTP");
    let other = create_warehouse(&server, &admin, "RECON-OTHER");
    let (_, sku) = create_sku(&server, &admin);
    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "recon-http-receipt-create",
        stock_bill_body(warehouse, sku, "3"),
    );
    approve_and_execute(&server, &admin, &receipt, None, "recon-http-receipt");

    let report: jxc_contracts::StockReconciliationReportDto =
        decode(server.get_response(&admin, "/api/v2/stocks/reconciliation"));
    assert!(report.balanced, "{:?}", report.issues);
    assert_eq!(report.stocks_scanned, 1);
    assert_eq!(report.flows_scanned, 1);
    assert_eq!(report.cost_flows_scanned, 1);

    let filtered: jxc_contracts::StockReconciliationReportDto = decode(server.get_response(
        &admin,
        &format!("/api/v2/stocks/reconciliation?warehouse_id={other}"),
    ));
    assert!(filtered.balanced);
    assert_eq!(filtered.stocks_scanned, 0);

    create_scoped_user(
        &server,
        tenant_id,
        "recon-no-scope",
        "sales",
        &[(warehouse, false, false)],
    );
    let viewer = server.client();
    server.login(&viewer, "recon-no-scope");
    let hidden: jxc_contracts::StockReconciliationReportDto =
        decode(server.get_response(&viewer, "/api/v2/stocks/reconciliation"));
    assert!(hidden.balanced);
    assert_eq!(hidden.stocks_scanned, 0);
    let forbidden = server.get_response(
        &viewer,
        &format!("/api/v2/stocks/reconciliation?warehouse_id={warehouse}"),
    );
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    // The report must not repair or mutate anything.
    let again: jxc_contracts::StockReconciliationReportDto =
        decode(server.get_response(&admin, "/api/v2/stocks/reconciliation"));
    assert_eq!(again.stocks_scanned, report.stocks_scanned);
    assert_eq!(again.flows_scanned, report.flows_scanned);
}

#[test]
fn expiry_query_covers_today_and_keeps_unexpired_and_zero_stock_out() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "EXPIRY-QUERY");
    let (_, sku) = create_sku(&server, &admin);
    let today = chrono::Utc::now().date_naive();
    for (key, batch, date, quantity) in [
        ("TODAY", "EXP-TODAY", today, "2"),
        (
            "LATER",
            "EXP-LATER",
            today + chrono::Duration::days(60),
            "3",
        ),
        ("ZERO", "EXP-ZERO", today + chrono::Duration::days(10), "1"),
        (
            "NOBATCH-EXPIRY",
            "",
            today + chrono::Duration::days(10),
            "4",
        ),
    ] {
        let receipt: StockBillDto = server.write(
            &admin,
            Method::POST,
            "/api/stock-bills",
            &format!("expiry-query-{key}-create"),
            json!({
                "bill_type": "purchase_in",
                "warehouse_id": warehouse,
                "lines": [{
                    "sku_id": sku, "batch_no": batch, "expire_date": date,
                    "quantity": quantity, "unit_price": "1"
                }]
            }),
        );
        approve_and_execute(
            &server,
            &admin,
            &receipt,
            None,
            &format!("expiry-query-{key}"),
        );
    }

    // Simulate aging for the two batches used by expiry/zero-stock assertions.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(server.process.database.to_str().unwrap())
            .await
            .unwrap();
        sqlx::query(
            "UPDATE stocks SET expire_date='2020-01-01' \
             WHERE sku_id=?1 AND batch_no IN ('EXP-ZERO','')",
        )
        .bind(sku.to_string())
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });

    // Consume the ZERO batch completely; zero-qty rows must not be listed.
    let issue: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "expiry-query-zero-issue-create",
        json!({
            "bill_type": "damage",
            "warehouse_id": warehouse,
            "reason": "过期销毁",
            "responsible_employee_id": employee_id(&server, &admin),
            "lines": [{ "sku_id": sku, "batch_no": "EXP-ZERO", "quantity": "1", "direction": "out" }]
        }),
    );
    approve(&server, &admin, &issue, "expiry-query-zero-issue");
    let destroyed: StockBillDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", issue.id),
        "expiry-query-zero-issue-execute",
        json!({
            "lines": [{ "detail_id": issue.details[0].id, "quantity": "1" }],
            "release_expired": true,
            "release_reason": "过期销毁审批"
        }),
    );
    assert_eq!(destroyed.status, "closed");

    // Expiry applies even when batch_no is empty.
    let no_batch_sale: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "expiry-query-no-batch-sale-create",
        json!({
            "bill_type": "sale_out",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "", "quantity": "1", "unit_price": "2" }]
        }),
    );
    approve(
        &server,
        &admin,
        &no_batch_sale,
        "expiry-query-no-batch-sale",
    );
    let blocked = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", no_batch_sale.id),
        "expiry-query-no-batch-blocked",
        json!({ "lines": [{ "detail_id": no_batch_sale.details[0].id, "quantity": "1" }] }),
    );
    assert_eq!(blocked.status(), StatusCode::BAD_REQUEST);

    let rows: Vec<jxc_contracts::ExpiringStockV2Dto> =
        decode(server.get_response(&admin, "/api/v2/stocks/expiring?days=30&limit=200"));
    assert_eq!(rows.len(), 2, "仅今天到期和无批次过期的正库存应入选");
    let today_row = rows.iter().find(|row| row.batch_no == "EXP-TODAY").unwrap();
    assert_eq!(today_row.days_remaining, 0);
    let no_batch = rows.iter().find(|row| row.batch_no.is_empty()).unwrap();
    let aged_date = chrono::NaiveDate::from_ymd_opt(2020, 1, 1).unwrap();
    assert_eq!(no_batch.expire_date, aged_date);
    assert_eq!(no_batch.days_remaining, (aged_date - today).num_days());
    assert!(rows.iter().all(|row| row.batch_no != "EXP-LATER"));
    assert!(rows.iter().all(|row| row.batch_no != "EXP-ZERO"));

    // days is clamped to at least one; the same rows remain visible.
    let clamped: Vec<jxc_contracts::ExpiringStockV2Dto> =
        decode(server.get_response(&admin, "/api/v2/stocks/expiring?days=0&limit=200"));
    assert_eq!(clamped.len(), 2);
}

fn save_setting(server: &TestServer, admin: &Client, key: &str, value: Value, idem: &str) {
    server.write::<jxc_contracts::SystemSettingDto>(
        admin,
        Method::PUT,
        &format!("/api/settings/{key}"),
        idem,
        json!({ "setting_key": key, "value": value }),
    );
}

#[test]
fn snapshot_count_allows_movements_and_recount_refreshes_traceably() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "RECOUNT");
    let (_, sku) = create_sku(&server, &admin);
    save_setting(
        &server,
        &admin,
        "inventory.check.freeze_mode",
        json!("snapshot"),
        "set-count-snapshot",
    );

    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "recount-receipt-create",
        json!({
            "bill_type": "purchase_in", "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "RC-A", "quantity": "10", "unit_price": "2" }]
        }),
    );
    approve_and_execute(&server, &admin, &receipt, None, "recount-receipt");

    let count: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "recount-count-create",
        json!({
            "bill_type": "check", "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "RC-A", "quantity": "0" }]
        }),
    );
    server.write::<StockBillDto>(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", count.id),
        "recount-count-submit",
        json!({}),
    );

    let sale: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "recount-sale-create",
        json!({
            "bill_type": "sale_out", "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "RC-A", "quantity": "3", "unit_price": "4" }]
        }),
    );
    approve(&server, &admin, &sale, "recount-sale");
    let shipped = execute_lines(
        &server,
        &admin,
        &sale,
        "recount-sale-execute",
        json!([{ "detail_id": sale.details[0].id, "quantity": "3" }]),
    );
    assert_eq!(shipped.status, "closed", "snapshot 模式不冻结其他作业");

    let recounted: jxc_contracts::RecountStockBillResponse = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/recount", count.id),
        "recount-action-key",
        json!({}),
    );
    assert_eq!(recounted.changes.len(), 1);
    assert_eq!(recounted.changes[0].previous_quantity, "10.0000");
    assert_eq!(recounted.changes[0].current_quantity, "7.0000");
    assert_eq!(recounted.bill.details[0].quantity, "7.0000");

    // A second recount without drift is a no-op and must not inflate version
    // through a separate audit event.
    let again: jxc_contracts::RecountStockBillResponse = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/recount", count.id),
        "recount-action-key-2",
        json!({}),
    );
    assert!(again.changes.is_empty());
    assert_eq!(again.bill.version, recounted.bill.version + 1);

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let audit_count: i64 = runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(server.process.database.to_str().unwrap())
            .await
            .unwrap();
        let count = sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit_logs WHERE tenant_id=?1 \
             AND action='stock.check_recount' AND object_id=?2",
        )
        .bind(login.user.tenant_id.to_string())
        .bind(count.id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        pool.close().await;
        count
    });
    assert_eq!(audit_count, 1, "只有实际变化才写重算审计");
}

#[test]
fn product_links_http_supports_default_binding_goods_and_scale_plu() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let product: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "links-http-product-create",
        json!({
            "sku": "LINKS-HTTP-P1",
            "name": "关联 HTTP 商品",
            "unit": "件",
            "image_url": "data:image/png;base64,T0xEEURBVEA="
        }),
    );

    let first: jxc_contracts::ProductSkuBindingDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/product-sku-bindings/ensure-default",
        "links-http-ensure-default",
        json!({ "product_id": product.id }),
    );
    let replay: jxc_contracts::ProductSkuBindingDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/product-sku-bindings/ensure-default",
        "links-http-ensure-default-replay",
        json!({ "product_id": product.id }),
    );
    assert_eq!(first.sku_id, replay.sku_id);

    let skus: Vec<jxc_contracts::SkuDto> = decode(server.get_response(&admin, "/api/v2/skus"));
    let sku = skus.iter().find(|item| item.id == first.sku_id).unwrap();
    assert_eq!(sku.conversion_rate, "1.000000");
    let goods: Vec<jxc_contracts::GoodsDto> = decode(server.get_response(&admin, "/api/v2/goods"));
    assert!(goods.iter().all(|item| item.image_url.is_none()));
    let goods_item: jxc_contracts::GoodsDto =
        decode(server.get_response(&admin, &format!("/api/v2/goods/{}", sku.goods_id)));
    assert_eq!(
        goods_item.image_url.as_deref(),
        Some("data:image/png;base64,T0xEEURBVEA=")
    );
    let bindings: Vec<jxc_contracts::ProductSkuBindingDto> =
        decode(server.get_response(&admin, "/api/v2/product-sku-bindings"));
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].product_id, product.id);

    let device: jxc_contracts::ScaleDeviceDto = server.write(
        &admin,
        Method::POST,
        "/api/scale-devices",
        "links-http-scale-device",
        json!({
            "code": "LINKS-SCALE", "name": "关联测试秤", "barcode_prefix": "22",
            "plu_length": 5, "value_kind": "weight", "value_digits": 5,
            "value_decimal_places": 3, "check_digit": false
        }),
    );
    let code: jxc_contracts::ProductScaleCodeDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/products/{}/scale-codes", product.id),
        "links-http-scale-code-create",
        json!({ "scale_device_id": device.id, "plu": "10001" }),
    );
    assert_eq!(code.sku_id, Some(first.sku_id));
    let codes: Vec<jxc_contracts::ProductScaleCodeDto> =
        decode(server.get_response(&admin, &format!("/api/products/{}/scale-codes", product.id)));
    assert_eq!(codes.len(), 1);
    assert_eq!(codes[0].plu, "10001");
    let updated: jxc_contracts::ProductScaleCodeDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/products/{}/scale-codes/{}", product.id, code.id),
        "links-http-scale-code-update",
        json!({ "plu": "10002", "active": false }),
    );
    assert_eq!(updated.plu, "10002");
    assert!(!updated.active);

    let anonymous = server.client();
    let unauthorized = server.write_response(
        &anonymous,
        Method::POST,
        "/api/v2/product-sku-bindings/ensure-default",
        "links-http-anonymous",
        json!({ "product_id": product.id }),
    );
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
}

#[test]
fn check_gain_cost_policy_supports_specified_and_last_receipt() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "GAIN-COST");
    let (_, sku) = create_sku(&server, &admin);

    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "gain-receipt-create",
        json!({
            "bill_type": "purchase_in", "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "GAIN-A", "quantity": "2", "unit_price": "3.5" }]
        }),
    );
    approve_and_execute(&server, &admin, &receipt, None, "gain-receipt");

    // Zero-balance row has no average cost, so average must fail rather than
    // silently posting a zero-value gain.
    let issue: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "gain-issue-create",
        json!({
            "bill_type": "damage", "warehouse_id": warehouse, "reason": "清空测试批次",
            "responsible_employee_id": employee_id(&server, &admin),
            "lines": [{ "sku_id": sku, "batch_no": "GAIN-A", "quantity": "2", "direction": "out" }]
        }),
    );
    approve(&server, &admin, &issue, "gain-issue");
    execute_lines(
        &server,
        &admin,
        &issue,
        "gain-issue-execute",
        json!([{ "detail_id": issue.details[0].id, "quantity": "2" }]),
    );
    let count: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "gain-count-create",
        json!({
            "bill_type": "check", "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "GAIN-A", "quantity": "0" }]
        }),
    );
    approve(&server, &admin, &count, "gain-count");
    let average_failure = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", count.id),
        "gain-average-failure",
        json!({ "lines": [{ "detail_id": count.details[0].id, "quantity": "1" }] }),
    );
    assert_eq!(average_failure.status(), StatusCode::BAD_REQUEST);

    save_setting(
        &server,
        &admin,
        "inventory.check.gain_cost_method",
        json!("specified"),
        "set-gain-specified",
    );
    let specified_missing_price = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/execute", count.id),
        "gain-specified-missing-price",
        json!({ "lines": [{ "detail_id": count.details[0].id, "quantity": "1" }] }),
    );
    assert_eq!(specified_missing_price.status(), StatusCode::BAD_REQUEST);

    // Unit price is entered on the count detail, not on the execution request.
    // Recreate the count with an explicit price after returning and voiding
    // the approved one through the supported state transitions.
    server.write::<StockBillDto>(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", count.id),
        "gain-count-unapprove",
        json!({}),
    );
    server.write::<StockBillDto>(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/void", count.id),
        "gain-count-void",
        json!({}),
    );
    let priced: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "gain-priced-count-create",
        json!({
            "bill_type": "check", "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "GAIN-A", "quantity": "0", "unit_price": "4.25" }]
        }),
    );
    approve(&server, &admin, &priced, "gain-priced-count");
    let gained = execute_lines(
        &server,
        &admin,
        &priced,
        "gain-priced-execute",
        json!([{ "detail_id": priced.details[0].id, "quantity": "1" }]),
    );
    assert_eq!(gained.status, "closed");
    assert_eq!(gained.details[0].cost_amount.as_deref(), Some("4.2500"));

    save_setting(
        &server,
        &admin,
        "inventory.check.gain_cost_method",
        json!("last_receipt"),
        "set-gain-last-receipt",
    );
    let second: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "gain-second-count-create",
        json!({
            "bill_type": "check", "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "batch_no": "GAIN-A", "quantity": "1" }]
        }),
    );
    approve(&server, &admin, &second, "gain-second-count");
    let second = execute_lines(
        &server,
        &admin,
        &second,
        "gain-second-execute",
        json!([{ "detail_id": second.details[0].id, "quantity": "2" }]),
    );
    // Current book is one, physical count is two, so one gain is valued at the
    // latest non-check receipt cost (3.5), not at the specified 4.25.
    assert_eq!(second.details[0].cost_amount.as_deref(), Some("3.5000"));
}

#[test]
fn reverse_execute_requires_admin_and_writes_atomic_audit() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "REV-A");
    let (_, sku) = create_sku(&server, &admin);
    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "reverse-http-create-0001",
        stock_bill_body(warehouse, sku, "5"),
    );
    approve_and_execute(&server, &admin, &receipt, None, "reverse-http");

    let tenant_id = login.user.tenant_id;
    let keeper_id = create_scoped_user(
        &server,
        tenant_id,
        "reverse-keeper",
        "warehouse",
        &[(warehouse, true, true)],
    );
    let keeper = server.client();
    server.login(&keeper, "reverse-keeper");
    let forbidden = server.write_response(
        &keeper,
        Method::POST,
        &format!("/api/stock-bills/{}/reverse-execute", receipt.id),
        "reverse-http-keeper-key",
        json!({}),
    );
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    let reversed: StockBillDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/reverse-execute", receipt.id),
        "reverse-http-admin-key",
        json!({}),
    );
    assert_eq!(reversed.status, "approved");
    assert_eq!(reversed.details[0].executed_quantity, "0.0000");

    let replay: StockBillDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/reverse-execute", receipt.id),
        "reverse-http-admin-key",
        json!({}),
    );
    assert_eq!(replay.version, reversed.version);

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let pool = runtime
        .block_on(sqlx::SqlitePool::connect(
            server.process.database.to_str().unwrap(),
        ))
        .unwrap();
    let audit_count: i64 = runtime
        .block_on(
            sqlx::query_scalar(
                "SELECT COUNT(*) FROM audit_logs \
             WHERE action='stock_bill.reverse_execute' AND object_id=?1",
            )
            .bind(receipt.id.to_string())
            .fetch_one(&pool),
        )
        .unwrap();
    assert_eq!(audit_count, 1, "幂等重放不重复审计");
    let flows: i64 = runtime
        .block_on(
            sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows WHERE bill_id=?1")
                .bind(receipt.id.to_string())
                .fetch_one(&pool),
        )
        .unwrap();
    // Original inbound + reverse posting.
    assert_eq!(flows, 2);
    let actor: String = runtime
        .block_on(
            sqlx::query_scalar(
                "SELECT user_id FROM audit_logs WHERE action='stock_bill.reverse_execute' LIMIT 1",
            )
            .fetch_one(&pool),
        )
        .unwrap();
    assert_ne!(actor, keeper_id.to_string());
    runtime.block_on(pool.close());
}

#[test]
fn cost_adjust_http_and_accounting_period_close_reopen_audit() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let warehouse = create_warehouse(&server, &admin, "PERIOD-A");
    let (_, sku) = create_sku(&server, &admin);

    let receipt: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "period-receipt-create-0001",
        json!({
            "bill_type": "purchase_in",
            "bill_date": "2026-11-15T00:00:00Z",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "quantity": "10", "unit_price": "2.5" }]
        }),
    );
    approve_and_execute(&server, &admin, &receipt, None, "period-receipt");

    let adjust: StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "period-cost-adjust-create-0001",
        json!({
            "bill_type": "cost_adjust",
            "bill_date": "2026-11-16T00:00:00Z",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "quantity": "1", "unit_price": "3.60" }]
        }),
    );
    assert_eq!(adjust.bill_type, "cost_adjust");

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let pool = runtime
        .block_on(sqlx::SqlitePool::connect(
            server.process.database.to_str().unwrap(),
        ))
        .unwrap();
    let period = "2026-11".to_string();

    let closed: jxc_contracts::AccountingPeriodDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/accounting-periods/{period}/close"),
        "period-close-key-0001",
        json!({ "reason": "月结" }),
    );
    assert_eq!(closed.status, "closed");
    let closed_again: jxc_contracts::AccountingPeriodDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/accounting-periods/{period}/close"),
        "period-close-key-0002",
        json!({}),
    );
    assert_eq!(closed_again.status, "closed");

    let blocked = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/submit", adjust.id),
        "period-adjust-submit-blocked",
        json!({}),
    );
    assert_eq!(blocked.status(), StatusCode::CONFLICT);
    let blocked_create = server.write_response(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "period-create-blocked-0001",
        json!({
            "bill_type": "purchase_in",
            "bill_date": "2026-11-20T00:00:00Z",
            "warehouse_id": warehouse,
            "lines": [{ "sku_id": sku, "quantity": "1", "unit_price": "2.5" }]
        }),
    );
    assert_eq!(blocked_create.status(), StatusCode::CONFLICT);

    let missing_reason = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/v2/accounting-periods/{period}/reopen"),
        "period-reopen-no-reason",
        json!({}),
    );
    assert_eq!(missing_reason.status(), StatusCode::BAD_REQUEST);

    let reopened: jxc_contracts::AccountingPeriodDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/accounting-periods/{period}/reopen"),
        "period-reopen-key-0001",
        json!({ "reason": "补录成本调整单" }),
    );
    assert_eq!(reopened.status, "open");
    approve(&server, &admin, &adjust, "period-adjust");
    let adjusted = execute_lines(&server, &admin, &adjust, "period-adjust-execute", json!([]));
    assert_eq!(adjusted.status, "closed");

    let (stock, flow, audit_count, app_audit_count) = runtime.block_on(async {
        let stock: (i64, i64, i64) =
            sqlx::query_as("SELECT qty,avg_cost,total_amount FROM stocks WHERE sku_id=?1")
                .bind(sku.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
        let flow: (String, i64) = sqlx::query_as(
            "SELECT direction,qty FROM stock_flows WHERE bill_id=?1 AND direction='adjust'",
        )
        .bind(adjust.id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        let audit_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM accounting_period_audits WHERE period=?1")
                .bind(&period)
                .fetch_one(&pool)
                .await
                .unwrap();
        let app_audit_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit_logs \
             WHERE object_type='accounting_period' AND object_id=?1",
        )
        .bind(&period)
        .fetch_one(&pool)
        .await
        .unwrap();
        (stock, flow, audit_count, app_audit_count)
    });
    assert_eq!(stock, (100_000, 3_600_000, 360_000));
    assert_eq!(flow, ("adjust".to_string(), 0));
    assert_eq!(audit_count, 2, "重复结账不重复审计");
    assert_eq!(app_audit_count, 2, "close/reopen 均进入统一审计");

    let listed: jxc_contracts::AccountingPeriodListResponse = decode(server.get_response(
        &admin,
        &format!("/api/v2/accounting-periods?from={period}&to={period}"),
    ));
    assert_eq!(listed.items.len(), 1);
    assert_eq!(listed.items[0].status, "open");
    runtime.block_on(pool.close());
}

#[test]
fn cost_layers_endpoint_is_authenticated_and_warehouse_scoped() {
    let server = TestServer::start();
    let anonymous = server.client();
    let path = format!(
        "/api/v2/cost-layers?warehouse_id={}&sku_id={}",
        Uuid::now_v7(),
        Uuid::now_v7()
    );
    assert_eq!(
        server.get_response(&anonymous, &path).status(),
        StatusCode::UNAUTHORIZED
    );

    let client = server.client();
    let _admin = server.login(&client, "admin");
    let warehouse = create_warehouse(&server, &client, "COST-LAYER");
    let sku = create_sku(&server, &client).1;
    let layers: Vec<CostLayerDto> = decode(server.get_response(
        &client,
        &format!("/api/v2/cost-layers?warehouse_id={warehouse}&sku_id={sku}"),
    ));
    assert!(layers.is_empty());

    let forbidden = server.get_response(
        &client,
        &format!(
            "/api/v2/cost-layers?warehouse_id={}&sku_id={sku}",
            Uuid::now_v7()
        ),
    );
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
}

#[test]
fn costing_method_change_requires_admin_approves_and_respects_closed_period() {
    let server = TestServer::start();
    let anonymous = server.client();
    assert_eq!(
        server
            .get_response(&anonymous, "/api/costing-method-changes")
            .status(),
        StatusCode::UNAUTHORIZED
    );

    let admin = server.client();
    let _login = server.login(&admin, "admin");
    let today = chrono::Utc::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();

    // 非管理员不能提交变更。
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
    let tenant_id: String = runtime.block_on(async {
        sqlx::query_scalar("SELECT tenant_id FROM users WHERE username='admin'")
            .fetch_one(&pool)
            .await
            .unwrap()
    });
    runtime.block_on(async {
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES (?1,?2,'sales-cmc',?3,'销售','sales',1)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(&tenant_id)
        .bind(&password_hash)
        .execute(&pool)
        .await
        .unwrap();
    });
    let sales = server.client();
    server.login(&sales, "sales-cmc");
    let forbidden = server.write_response(
        &sales,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-sales-forbidden",
        json!({ "target_method": "fifo", "effective_date": today, "reason": "切换" }),
    );
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    // 管理员提交并审批通过。
    let change: jxc_contracts::CostingMethodChangeDto = server.write(
        &admin,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-request-1",
        json!({ "target_method": "fifo", "effective_date": today, "reason": "期初切换" }),
    );
    assert_eq!(change.status, "pending");
    let list: jxc_contracts::Page<jxc_contracts::CostingMethodChangeDto> =
        decode(server.get_response(&admin, "/api/costing-method-changes?limit=50&offset=0"));
    assert_eq!(list.total, 1);

    let approved: jxc_contracts::CostingMethodChangeDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/costing-method-changes/{}/decide", change.id),
        "cmc-approve-1",
        json!({ "approve": true, "reason": "同意切换" }),
    );
    assert_eq!(approved.status, "approved");
    let duplicate = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/costing-method-changes/{}/decide", change.id),
        "cmc-approve-2",
        json!({ "approve": true, "reason": "再次同意" }),
    );
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);
    let audit_count: i64 = runtime.block_on(async {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit_logs WHERE action='costing_method_change.approve'",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    });
    assert_eq!(audit_count, 1);

    // 生效日期所在期间已结账时，审批被拒绝。
    let period = chrono::Utc::now().format("%Y-%m").to_string();
    let _: jxc_contracts::AccountingPeriodDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/accounting-periods/{period}/close"),
        "cmc-close-period",
        json!({ "reason": "月结" }),
    );
    let change2: jxc_contracts::CostingMethodChangeDto = server.write(
        &admin,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-request-2",
        json!({ "target_method": "specific", "effective_date": today, "reason": "再次切换" }),
    );
    let blocked = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/costing-method-changes/{}/decide", change2.id),
        "cmc-approve-blocked",
        json!({ "approve": true, "reason": "同意" }),
    );
    assert_eq!(blocked.status(), StatusCode::CONFLICT);
    runtime.block_on(pool.close());
}

#[test]
fn costing_method_change_sku_scope_enforces_approval_boundaries() {
    let server = TestServer::start();
    let admin = server.client();
    let _login = server.login(&admin, "admin");
    let (_goods, sku) = create_sku(&server, &admin);
    let sku_text = sku.to_string();
    let today = chrono::Utc::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();
    let tomorrow = (chrono::Utc::now().date_naive() + chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let pool = runtime
        .block_on(sqlx::SqlitePool::connect(
            server.process.database.to_str().unwrap(),
        ))
        .unwrap();

    // 租户级取消和不属于本租户的 SKU 均被拒绝。
    let tenant_cancel = server.write_response(
        &admin,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-sku-tenant-cancel",
        json!({
            "change_kind": "cancel",
            "effective_date": today,
            "reason": "租户级取消无效"
        }),
    );
    assert_eq!(tenant_cancel.status(), StatusCode::BAD_REQUEST);
    let unknown_sku = server.write_response(
        &admin,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-sku-unknown",
        json!({
            "change_kind": "request",
            "sku_id": Uuid::now_v7(),
            "target_method": "fifo",
            "effective_date": today,
            "reason": "未知 SKU"
        }),
    );
    assert_eq!(unknown_sku.status(), StatusCode::NOT_FOUND);

    // 没有生效覆盖时不能提交取消。
    let cancel_without_override = server.write_response(
        &admin,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-sku-cancel-none",
        json!({
            "change_kind": "cancel",
            "sku_id": sku,
            "effective_date": tomorrow,
            "reason": "尚无可取消覆盖"
        }),
    );
    assert_eq!(cancel_without_override.status(), StatusCode::CONFLICT);

    // SKU 级覆盖申请需审批；同一 SKU 同时只允许一条 pending。
    let request: jxc_contracts::CostingMethodChangeDto = server.write(
        &admin,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-sku-request",
        json!({
            "change_kind": "request",
            "sku_id": sku,
            "target_method": "fifo",
            "effective_date": today,
            "reason": "该 SKU 单独使用 FIFO"
        }),
    );
    assert_eq!(request.change_kind, "request");
    assert_eq!(request.sku_id, Some(sku_text.clone()));
    assert_eq!(request.target_method.as_deref(), Some("fifo"));
    assert_eq!(request.status, "pending");

    let filtered: jxc_contracts::Page<jxc_contracts::CostingMethodChangeDto> =
        decode(server.get_response(
            &admin,
            &format!("/api/costing-method-changes?sku_id={sku}&limit=50&offset=0"),
        ));
    assert_eq!(filtered.total, 1);
    assert_eq!(filtered.items[0].id, request.id);

    let duplicate = server.write_response(
        &admin,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-sku-duplicate",
        json!({
            "change_kind": "request",
            "sku_id": sku,
            "target_method": "specific",
            "effective_date": today,
            "reason": "重复申请"
        }),
    );
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);

    let approved: jxc_contracts::CostingMethodChangeDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/costing-method-changes/{}/decide", request.id),
        "cmc-sku-approve",
        json!({ "approve": true, "reason": "同意 SKU 覆盖" }),
    );
    assert_eq!(approved.status, "approved");
    let detail_text: String = runtime.block_on(async {
        sqlx::query_scalar(
            "SELECT detail FROM audit_logs \
             WHERE action='costing_method_change.approve' AND object_id=?1",
        )
        .bind(approved.id.clone())
        .fetch_one(&pool)
        .await
        .unwrap()
    });
    let detail: Value = serde_json::from_str(&detail_text).unwrap();
    assert_eq!(detail["change_kind"].as_str(), Some("request"));
    assert_eq!(detail["sku_id"].as_str(), Some(sku_text.as_str()));
    assert_eq!(detail["target_method"].as_str(), Some("fifo"));

    // 取消申请同样需要审批，并从指定生效日起恢复继承。
    let cancel: jxc_contracts::CostingMethodChangeDto = server.write(
        &admin,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-sku-cancel",
        json!({
            "change_kind": "cancel",
            "sku_id": sku,
            "effective_date": tomorrow,
            "reason": "恢复租户级方法"
        }),
    );
    assert_eq!(cancel.change_kind, "cancel");
    assert_eq!(cancel.sku_id, Some(sku_text.clone()));
    assert!(cancel.target_method.is_none());
    let cancel_approved: jxc_contracts::CostingMethodChangeDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/costing-method-changes/{}/decide", cancel.id),
        "cmc-sku-cancel-approve",
        json!({ "approve": true, "reason": "同意取消覆盖" }),
    );
    assert_eq!(cancel_approved.status, "approved");

    let second_cancel = server.write_response(
        &admin,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-sku-cancel-again",
        json!({
            "change_kind": "cancel",
            "sku_id": sku,
            "effective_date": tomorrow,
            "reason": "重复取消"
        }),
    );
    assert_eq!(second_cancel.status(), StatusCode::CONFLICT);

    // SKU 级审批同样受已结账期间约束。
    let blocked_request: jxc_contracts::CostingMethodChangeDto = server.write(
        &admin,
        Method::POST,
        "/api/costing-method-changes",
        "cmc-sku-closed-request",
        json!({
            "change_kind": "request",
            "sku_id": sku,
            "target_method": "specific",
            "effective_date": today,
            "reason": "已结账期间测试"
        }),
    );
    let period = chrono::Utc::now().format("%Y-%m").to_string();
    let _: jxc_contracts::AccountingPeriodDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/accounting-periods/{period}/close"),
        "cmc-sku-close-period",
        json!({ "reason": "月结" }),
    );
    let blocked = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/costing-method-changes/{}/decide", blocked_request.id),
        "cmc-sku-closed-approve",
        json!({ "approve": true, "reason": "同意" }),
    );
    assert_eq!(blocked.status(), StatusCode::CONFLICT);
    runtime.block_on(pool.close());
}

#[allow(clippy::too_many_arguments)]
fn execute_closing_bill(
    server: &TestServer,
    admin: &Client,
    warehouse: Uuid,
    sku: Uuid,
    bill_type: &str,
    quantity: &str,
    unit_price: &str,
    key: &str,
) {
    let body = json!({
        "bill_type": bill_type,
        "warehouse_id": warehouse,
        "lines": [{ "sku_id": sku, "quantity": quantity, "unit_price": unit_price }]
    });
    let bill: StockBillDto = server.write(
        admin,
        Method::POST,
        "/api/stock-bills",
        &format!("{key}-create"),
        body,
    );
    approve_and_execute(server, admin, &bill, None, key);
}

#[test]
fn month_end_closing_requires_admin_blocks_closed_period_and_allows_recompute() {
    let server = TestServer::start();
    let anonymous = server.client();
    assert_eq!(
        server
            .get_response(&anonymous, "/api/month-end-closings")
            .status(),
        StatusCode::UNAUTHORIZED
    );

    let admin = server.client();
    server.login(&admin, "admin");
    let period = chrono::Utc::now().format("%Y-%m").to_string();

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
    let tenant_id: String = runtime.block_on(async {
        sqlx::query_scalar("SELECT tenant_id FROM users WHERE username='admin'")
            .fetch_one(&pool)
            .await
            .unwrap()
    });
    runtime.block_on(async {
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES (?1,?2,'sales-mec',?3,'销售','sales',1)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(&tenant_id)
        .bind(&password_hash)
        .execute(&pool)
        .await
        .unwrap();
    });
    let sales = server.client();
    server.login(&sales, "sales-mec");

    save_setting(
        &server,
        &admin,
        "inventory.costing_method",
        json!("monthly_average"),
        "mec-setting-monthly",
    );
    let warehouse = create_warehouse(&server, &admin, "MEC-HTTP");
    let (_, sku) = create_sku(&server, &admin);
    let scope = json!({
        "period": period,
        "warehouse_id": warehouse.to_string(),
        "sku_id": sku.to_string()
    });

    let forbidden = server.write_response(
        &sales,
        Method::POST,
        "/api/month-end-closings",
        "mec-sales-forbidden",
        scope.clone(),
    );
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    execute_closing_bill(
        &server,
        &admin,
        warehouse,
        sku,
        "purchase_in",
        "10",
        "10",
        "mec-receipt-1",
    );
    execute_closing_bill(
        &server,
        &admin,
        warehouse,
        sku,
        "sale_out",
        "5",
        "10",
        "mec-issue-1",
    );
    execute_closing_bill(
        &server,
        &admin,
        warehouse,
        sku,
        "purchase_in",
        "10",
        "20",
        "mec-receipt-2",
    );

    let closing: jxc_contracts::MonthEndClosingDto = server.write(
        &admin,
        Method::POST,
        "/api/month-end-closings",
        "mec-calculate-1",
        scope.clone(),
    );
    assert_eq!(closing.status, "calculated");
    assert_eq!(closing.lines.len(), 1);
    let duplicate = server.write_response(
        &admin,
        Method::POST,
        "/api/month-end-closings",
        "mec-calculate-duplicate",
        scope.clone(),
    );
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);

    let reviewed: jxc_contracts::MonthEndClosingDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/month-end-closings/{}/review", closing.id),
        "mec-review-1",
        json!({}),
    );
    assert_eq!(reviewed.status, "reviewed");
    let locked: jxc_contracts::MonthEndClosingDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/month-end-closings/{}/lock", closing.id),
        "mec-lock-1",
        json!({}),
    );
    assert_eq!(locked.status, "locked");
    let locked_again: jxc_contracts::MonthEndClosingDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/month-end-closings/{}/lock", closing.id),
        "mec-lock-2",
        json!({}),
    );
    assert_eq!(locked_again.id, closing.id);

    let flow_count: i64 = runtime.block_on(async {
        sqlx::query_scalar("SELECT COUNT(*) FROM stock_cost_flows WHERE closing_id=?1")
            .bind(closing.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap()
    });
    assert_eq!(flow_count, 1, "重复锁定不能生成重复调整流水");

    let _: jxc_contracts::AccountingPeriodDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/accounting-periods/{period}/close"),
        "mec-close-period",
        json!({ "reason": "月结锁定" }),
    );
    let blocked_reopen = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/month-end-closings/{}/reopen", closing.id),
        "mec-reopen-blocked",
        json!({ "reason": "重算差异" }),
    );
    assert_eq!(blocked_reopen.status(), StatusCode::CONFLICT);
    let blocked_calculate = server.write_response(
        &admin,
        Method::POST,
        "/api/month-end-closings",
        "mec-calculate-blocked",
        scope.clone(),
    );
    assert_eq!(blocked_calculate.status(), StatusCode::CONFLICT);

    let _: jxc_contracts::AccountingPeriodDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/accounting-periods/{period}/reopen"),
        "mec-reopen-period",
        json!({ "reason": "允许月结重算" }),
    );
    let reopened: jxc_contracts::MonthEndClosingDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/month-end-closings/{}/reopen", closing.id),
        "mec-reopen-1",
        json!({ "reason": "重算差异" }),
    );
    assert_eq!(reopened.status, "reopened");
    let reversed: i64 = runtime.block_on(async {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM stock_cost_flows \
             WHERE closing_id=?1 AND reversed=1",
        )
        .bind(closing.id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap()
    });
    assert_eq!(reversed, 1, "反结账必须冲销调整流水");

    let again: jxc_contracts::MonthEndClosingDto = server.write(
        &admin,
        Method::POST,
        "/api/month-end-closings",
        "mec-calculate-again",
        scope,
    );
    assert_eq!(again.status, "calculated");
    assert_ne!(again.id, closing.id, "反结账后应生成新的月结单");
    runtime.block_on(pool.close());
}
