use std::{
    net::TcpListener,
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::Duration,
};

use jxc_contracts::{
    AliasDto, ApiError, ApiResponse, CompanyDto, LoginRequest, LoginResponse, Page, PartnerDto,
    PermissionsDto, ProductDto, PurchaseOrderDto, SalesOrderDto, WarehouseDto,
};
use reqwest::{StatusCode, blocking::Client, cookie::Jar};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

struct ServerProcess(Child);

impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn test_database_url() -> String {
    let url = std::env::var("JXC_TEST_DATABASE_URL")
        .expect("JXC_TEST_DATABASE_URL 必须指向专用测试库（数据库名应以 _test 结尾）");
    let (before_query, _) = url.split_once('?').unwrap_or((&url, ""));
    let database = before_query
        .rsplit_once('/')
        .map(|(_, database)| database)
        .unwrap_or_default();
    assert!(
        database.ends_with("_test"),
        "拒绝在非测试数据库执行重置：数据库名 `{database}` 必须以 `_test` 结尾"
    );
    url
}

async fn reset_database(url: &str) {
    let pool = sqlx::PgPool::connect(url).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn spawn_server(database_url: String, port: u16) -> ServerProcess {
    ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_jxc-server"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env("DATABASE_URL", database_url)
            .env("HOST", "127.0.0.1")
            .env("PORT", port.to_string())
            .env("RUN_MIGRATIONS", "true")
            .env("COOKIE_SECURE", "false")
            .env("BOOTSTRAP_ADMIN_USERNAME", "admin")
            .env("BOOTSTRAP_ADMIN_PASSWORD", "test-admin-password")
            .env("RUST_LOG", "warn")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    )
}

fn client() -> Client {
    let jar = Arc::new(Jar::default());
    Client::builder()
        .cookie_provider(jar)
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap()
}

fn base(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn decode<T: serde::de::DeserializeOwned>(response: reqwest::blocking::Response) -> T {
    let status = response.status();
    let text = response.text().unwrap();
    assert!(status.is_success(), "HTTP {status}: {text}");
    serde_json::from_str::<ApiResponse<T>>(&text)
        .unwrap_or_else(|error| panic!("响应格式错误: {error}: {text}"))
        .data
}

fn write<T: serde::de::DeserializeOwned>(
    client: &Client,
    method: reqwest::Method,
    url: &str,
    key: &str,
    body: Value,
) -> T {
    decode(
        client
            .request(method, url)
            .header("Idempotency-Key", key)
            .json(&body)
            .send()
            .unwrap(),
    )
}

#[test]
#[ignore = "requires JXC_TEST_DATABASE_URL and a disposable PostgreSQL database"]
fn api_end_to_end_inventory_idempotency_and_concurrency() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let database_url = test_database_url();
    runtime.block_on(reset_database(&database_url));
    let port = free_port();
    let mut secondary_port = free_port();
    while secondary_port == port {
        secondary_port = free_port();
    }
    let mut _server = spawn_server(database_url.clone(), port);
    let mut _secondary_server = spawn_server(database_url.clone(), secondary_port);
    let secondary_base = base(secondary_port);
    let base = base(port);
    let health_client = Client::builder()
        .timeout(Duration::from_millis(500))
        .build()
        .unwrap();

    for _ in 0..100 {
        assert!(
            _server.0.try_wait().unwrap().is_none(),
            "主 API 副本在冷启动期间退出"
        );
        assert!(
            _secondary_server.0.try_wait().unwrap().is_none(),
            "第二个 API 副本在冷启动期间退出"
        );
        let primary_ready = health_client
            .get(format!("{base}/health/ready"))
            .send()
            .is_ok_and(|response| response.status().is_success());
        let secondary_ready = health_client
            .get(format!("{secondary_base}/health/ready"))
            .send()
            .is_ok_and(|response| response.status().is_success());
        if primary_ready && secondary_ready {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    assert!(
        health_client
            .get(format!("{base}/health/ready"))
            .send()
            .unwrap()
            .status()
            .is_success()
    );
    assert!(
        health_client
            .get(format!("{secondary_base}/health/ready"))
            .send()
            .unwrap()
            .status()
            .is_success(),
        "第二个 API 副本应在空库并发冷启动后保持健康"
    );
    assert!(_secondary_server.0.try_wait().unwrap().is_none());
    let counts: (i64, i64) = runtime.block_on(async {
        let pool = sqlx::PgPool::connect(&database_url).await.unwrap();
        let tenants: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tenants")
            .fetch_one(&pool)
            .await
            .unwrap();
        let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&pool)
            .await
            .unwrap();
        pool.close().await;
        (tenants, users)
    });
    assert_eq!(counts, (1, 1), "并发引导只能创建一个租户和管理员");
    drop(_secondary_server);

    let anonymous = client();
    assert_eq!(
        anonymous
            .get(format!("{base}/api/products"))
            .send()
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    let api = client();
    let login: LoginResponse = decode(
        api.post(format!("{base}/api/auth/login"))
            .json(&LoginRequest {
                username: "admin".into(),
                password: "test-admin-password".into(),
            })
            .send()
            .unwrap(),
    );
    assert_eq!(login.user.role, "admin");
    let company_body = json!({
        "name": "端到端示例公司",
        "short_name": "端到端示例",
        "unified_social_credit_code": "91310000EXAMPLE0003",
        "contact_name": "测试联系人",
        "phone": "010-00000000",
        "email": "test@example.com",
        "address": "北京市示例路 1 号",
        "invoice_title": "端到端示例公司",
        "tax_number": "91310000EXAMPLE0003",
        "invoice_address": "北京市示例路 2 号",
        "invoice_phone": "010-00000001",
        "invoice_email": "invoice@example.com",
        "bank_name": "示例银行北京分行",
        "bank_account_name": "端到端示例公司",
        "bank_account_no": "6222000000000000002",
        "remark": "公司信息接口验收",
        "tenant_id": Uuid::new_v4()
    });
    let company: CompanyDto = write(
        &api,
        reqwest::Method::PUT,
        &format!("{base}/api/company"),
        "company-e2e-000001",
        company_body,
    );
    assert_eq!(company.name, "端到端示例公司");
    assert_eq!(company.tenant_id, login.user.tenant_id);
    assert_eq!(company.short_name.as_deref(), Some("端到端示例"));
    assert_eq!(company.invoice_title.as_deref(), Some("端到端示例公司"));
    assert_eq!(company.tax_number.as_deref(), Some("91310000EXAMPLE0003"));
    assert_eq!(company.bank_name.as_deref(), Some("示例银行北京分行"));
    assert_eq!(
        company.bank_account_no.as_deref(),
        Some("6222000000000000002")
    );
    let current_company: CompanyDto =
        decode(api.get(format!("{base}/api/company")).send().unwrap());
    assert_eq!(company, current_company);
    let permissions: PermissionsDto = decode(
        api.get(format!("{base}/api/auth/permissions"))
            .send()
            .unwrap(),
    );
    assert!(permissions.manage_master_data);
    assert!(permissions.manage_inventory);
    assert!(permissions.manage_purchase);
    assert!(permissions.manage_sales);

    let missing_key = api
        .post(format!("{base}/api/products"))
        .json(&json!({
            "sku": "NO-KEY",
            "name": "缺少幂等键",
            "specification": null,
            "unit": "件"
        }))
        .send()
        .unwrap();
    assert_eq!(missing_key.status(), StatusCode::BAD_REQUEST);

    let product_body = json!({
        "sku": "SKU-CONCURRENCY",
        "name": "并发测试商品",
        "specification": "测试规格",
        "unit": "件",
        "create_shared_goods": true
    });
    let product: ProductDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/products"),
        "product-create-idempotency",
        product_body.clone(),
    );
    let replay: ProductDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/products"),
        "product-create-idempotency",
        product_body.clone(),
    );
    assert_eq!(product.id, replay.id);

    // 旧采购/销售出入库已切换到 v2 批次账本，必须通过显式商品→SKU 绑定。
    let bindings: Vec<jxc_contracts::ProductSkuBindingDto> = decode(
        api.get(format!("{base}/api/v2/product-sku-bindings"))
            .send()
            .unwrap(),
    );
    let sku_id = bindings
        .into_iter()
        .find(|binding| binding.product_id == product.id)
        .expect("共享商品创建后应自动绑定默认 SKU")
        .sku_id;

    let duplicate = api
        .post(format!("{base}/api/products"))
        .header("Idempotency-Key", "product-create-duplicate-sku")
        .json(&product_body)
        .send()
        .unwrap();
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);
    let duplicate_body: ApiError = serde_json::from_str(&duplicate.text().unwrap()).unwrap();
    assert_eq!(duplicate_body.code, "CONFLICT");

    let alias: AliasDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/products/{}/aliases", product.id),
        "product-alias-create",
        json!({ "name": "商品展示别名" }),
    );
    assert_eq!(alias.sort_order, 1);
    assert_eq!(alias.source, "manual");
    let aliases: Page<AliasDto> = decode(
        api.get(format!("{base}/api/products/{}/aliases", product.id))
            .send()
            .unwrap(),
    );
    assert_eq!(aliases.total, 1);
    assert_eq!(aliases.items[0].id, alias.id);

    let invalid_display = api
        .put(format!("{base}/api/products/{}/display-alias", product.id))
        .header("Idempotency-Key", "product-display-alias-invalid")
        .json(&json!({ "sort_order": 999 }))
        .send()
        .unwrap();
    assert_eq!(invalid_display.status(), StatusCode::NOT_FOUND);
    let selected: Option<AliasDto> = write(
        &api,
        reqwest::Method::PUT,
        &format!("{base}/api/products/{}/display-alias", product.id),
        "product-display-alias-select",
        json!({ "sort_order": 1 }),
    );
    assert_eq!(selected.map(|item| item.id), Some(alias.id));
    let displayed: ProductDto = decode(
        api.get(format!("{base}/api/products/{}", product.id))
            .send()
            .unwrap(),
    );
    assert_eq!(displayed.display_name, "商品展示别名");
    assert_eq!(displayed.display_alias_id, Some(alias.id));
    assert_eq!(displayed.display_alias_sort_order, Some(1));
    let alias_search: Page<ProductDto> = decode(
        api.get(format!("{base}/api/products"))
            .query(&[("keyword", "商品展示别名")])
            .send()
            .unwrap(),
    );
    assert_eq!(alias_search.total, 1);
    assert_eq!(alias_search.items[0].id, product.id);
    assert_eq!(
        api.get(format!("{base}/api/products/{}/name-history", product.id))
            .send()
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );

    let disabled: AliasDto = write(
        &api,
        reqwest::Method::PUT,
        &format!("{base}/api/products/{}/aliases/{}", product.id, alias.id),
        "product-alias-disable",
        json!({ "name": "商品展示别名", "active": false, "sort_order": 1 }),
    );
    assert!(!disabled.active);
    let fallback: ProductDto = decode(
        api.get(format!("{base}/api/products/{}", product.id))
            .send()
            .unwrap(),
    );
    assert_eq!(fallback.display_name, product.name);
    assert_eq!(fallback.display_alias_id, None);
    assert_eq!(fallback.display_alias_sort_order, None);

    let warehouse: WarehouseDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/warehouses"),
        "warehouse-create-idempotency",
        json!({ "code": "WH-TEST", "name": "测试仓", "address": null }),
    );
    let supplier: PartnerDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/partners"),
        "supplier-create-idempotency",
        json!({
            "kind": "supplier",
            "code": "SUP-TEST",
            "name": "测试供应商",
            "contact_name": null,
            "phone": null
        }),
    );
    let customer: PartnerDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/partners"),
        "customer-create-idempotency",
        json!({
            "kind": "customer",
            "code": "CUS-TEST",
            "name": "测试客户",
            "contact_name": null,
            "phone": null
        }),
    );

    let page: Page<ProductDto> = decode(
        api.get(format!("{base}/api/products"))
            .query(&[("limit", 1), ("offset", 0)])
            .send()
            .unwrap(),
    );
    assert_eq!(page.limit, 1);
    assert_eq!(page.offset, 0);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.total, 1);

    let race: SalesOrderDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/sales-orders"),
        "sales-state-race-create",
        json!({
            "customer_id": customer.id,
            "warehouse_id": warehouse.id,
            "lines": [{ "product_id": product.id, "quantity": "1", "unit_price": "1.00" }]
        }),
    );
    let api = Arc::new(api);
    let base = Arc::new(base);
    let handles: Vec<_> = [("cancel", "cancel-a"), ("cancel", "cancel-b")]
        .into_iter()
        .map(|(action, key)| {
            let api = api.clone();
            let base = base.clone();
            thread::spawn(move || {
                api.post(format!("{base}/api/sales-orders/{}/{action}", race.id))
                    .header("Idempotency-Key", format!("sales-race-{key}"))
                    .send()
                    .unwrap()
                    .status()
            })
        })
        .collect();
    let race_statuses: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(
        race_statuses
            .iter()
            .filter(|status| status.is_success())
            .count(),
        1
    );
    assert_eq!(
        race_statuses
            .iter()
            .filter(|status| !status.is_success())
            .count(),
        1
    );
    let race_result: SalesOrderDto = decode(
        api.get(format!("{base}/api/sales-orders/{}", race.id))
            .send()
            .unwrap(),
    );
    assert_eq!(race_result.status.as_str(), "cancelled");
    let api = Arc::try_unwrap(api).unwrap();
    let base = Arc::try_unwrap(base).unwrap();

    let purchase: PurchaseOrderDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/purchase-orders"),
        "purchase-create-idempotency",
        json!({
            "supplier_id": supplier.id,
            "warehouse_id": warehouse.id,
            "lines": [{
                "product_id": product.id,
                "quantity": "10",
                "unit_price": "12.50"
            }]
        }),
    );
    let purchase: PurchaseOrderDto = decode(
        api.post(format!("{base}/api/purchase-orders/{}/submit", purchase.id))
            .header("Idempotency-Key", "purchase-submit-idempotency")
            .send()
            .unwrap(),
    );
    let receipt_body = json!({
        "lines": [{
            "line_id": purchase.lines[0].id,
            "quantity": "10"
        }]
    });
    let purchase: PurchaseOrderDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/purchase-orders/{}/receive", purchase.id),
        "purchase-receive-idempotency",
        receipt_body.clone(),
    );
    assert_eq!(purchase.status, "completed");
    let persisted: PurchaseOrderDto = decode(
        api.get(format!("{base}/api/purchase-orders/{}", purchase.id))
            .send()
            .unwrap(),
    );
    assert_eq!(persisted.status, "completed");
    let replay: PurchaseOrderDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/purchase-orders/{}/receive", purchase.id),
        "purchase-receive-idempotency",
        receipt_body,
    );
    assert_eq!(replay.id, purchase.id);

    let sales: SalesOrderDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/sales-orders"),
        "sales-create-idempotency",
        json!({
            "customer_id": customer.id,
            "warehouse_id": warehouse.id,
            "lines": [{
                "product_id": product.id,
                "quantity": "4",
                "unit_price": "15.00"
            }]
        }),
    );
    let sales: SalesOrderDto = decode(
        api.post(format!("{base}/api/sales-orders/{}/submit", sales.id))
            .header("Idempotency-Key", "sales-submit-idempotency")
            .send()
            .unwrap(),
    );
    let sales: SalesOrderDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/sales-orders/{}/ship", sales.id),
        "sales-ship-idempotency",
        json!({ "lines": [{ "line_id": sales.lines[0].id, "quantity": "4" }] }),
    );
    assert_eq!(sales.status, "completed");

    let balances: Vec<jxc_contracts::StockBalanceV2Dto> = decode(
        api.get(format!("{base}/api/v2/stocks"))
            .query(&[("sku_id", sku_id.to_string())])
            .send()
            .unwrap(),
    );
    assert_eq!(balances[0].quantity, "6.0000");

    let concurrent: SalesOrderDto = write(
        &api,
        reqwest::Method::POST,
        &format!("{base}/api/sales-orders"),
        "sales-concurrent-create",
        json!({
            "customer_id": customer.id,
            "warehouse_id": warehouse.id,
            "lines": [{
                "product_id": product.id,
                "quantity": "10",
                "unit_price": "1.00"
            }]
        }),
    );
    let concurrent: SalesOrderDto = decode(
        api.post(format!("{base}/api/sales-orders/{}/submit", concurrent.id))
            .header("Idempotency-Key", "sales-concurrent-submit")
            .send()
            .unwrap(),
    );
    let ship_body = json!({
        "lines": [{ "line_id": concurrent.lines[0].id, "quantity": "6" }]
    });

    let api = Arc::new(api);
    let base = Arc::new(base);
    let order_id = concurrent.id;
    let handles: Vec<_> = (0..2)
        .map(|index| {
            let api = api.clone();
            let base = base.clone();
            let ship_body = ship_body.clone();
            thread::spawn(move || {
                api.post(format!("{base}/api/sales-orders/{order_id}/ship"))
                    .header("Idempotency-Key", format!("concurrent-ship-{index}"))
                    .json(&ship_body)
                    .send()
                    .unwrap()
                    .status()
            })
        })
        .collect();
    let statuses: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(
        statuses.iter().filter(|status| status.is_success()).count(),
        1
    );
    assert_eq!(
        statuses
            .iter()
            .filter(|status| !status.is_success())
            .count(),
        1
    );

    let balances: Vec<jxc_contracts::StockBalanceV2Dto> = decode(
        api.get(format!("{base}/api/v2/stocks"))
            .query(&[("sku_id", sku_id.to_string())])
            .send()
            .unwrap(),
    );
    let total_quantity: Decimal = balances
        .iter()
        .map(|row| row.quantity.parse::<Decimal>().unwrap())
        .sum();
    assert_eq!(total_quantity, Decimal::ZERO);

    let movements: Vec<jxc_contracts::StockFlowV2Dto> = decode(
        api.get(format!("{base}/api/v2/stock-flows"))
            .query(&[("sku_id", sku_id.to_string()), ("limit", "200".to_string())])
            .send()
            .unwrap(),
    );
    assert_eq!(movements.len(), 3);
    assert!(
        movements
            .iter()
            .all(|movement| movement.quantity_after.parse::<Decimal>().unwrap() >= Decimal::ZERO)
    );

    let pool = runtime
        .block_on(sqlx::PgPool::connect(&database_url))
        .unwrap();
    let other_tenant = Uuid::new_v4();
    let other_user = Uuid::new_v4();
    let password_hash: String = runtime
        .block_on(
            sqlx::query_scalar("SELECT password_hash FROM users WHERE username='admin'")
                .fetch_one(&pool),
        )
        .unwrap();
    runtime
        .block_on(
            sqlx::query("INSERT INTO tenants (id, name) VALUES ($1, 'B')")
                .bind(other_tenant)
                .execute(&pool),
        )
        .unwrap();
    runtime
        .block_on(
            sqlx::query(
                "INSERT INTO users (id, tenant_id, username, password_hash, display_name, role, active) \
                 VALUES ($1, $2, 'other-tenant', $3, '其他租户用户', 'sales', TRUE)",
            )
            .bind(other_user)
            .bind(other_tenant)
            .bind(password_hash)
            .execute(&pool),
        )
        .unwrap();
    runtime.block_on(pool.close());
    let other_api = client();
    other_api
        .post(format!("{base}/api/auth/login"))
        .json(&LoginRequest {
            username: "other-tenant".into(),
            password: "test-admin-password".into(),
        })
        .send()
        .unwrap();
    let cross_tenant = other_api
        .get(format!("{base}/api/products/{}", product.id))
        .send()
        .unwrap();
    assert_eq!(cross_tenant.status(), StatusCode::NOT_FOUND);

    let deleted: ProductDto = write(
        &api,
        reqwest::Method::DELETE,
        &format!("{base}/api/products/{}", product.id),
        "product-soft-delete",
        json!({}),
    );
    assert!(!deleted.active);
}
