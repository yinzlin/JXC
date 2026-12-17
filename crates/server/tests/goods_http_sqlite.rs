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
    ApiResponse, GoodsDto, GoodsWithDefaultSkuDto, LoginRequest, LoginResponse,
    MasterDataAuditLogDto, Page, ProductScaleCodeDto, ScaleDeviceDto, SkuDto, SkuLegacyProductDto,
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

struct TestServer {
    base: String,
    #[allow(dead_code)]
    process: ServerProcess,
}

impl TestServer {
    fn start() -> Self {
        let port = free_port();
        let database = std::env::temp_dir().join(format!("jxc-goods-http-{}.db", Uuid::now_v7()));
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
                .is_ok_and(|r| r.status().is_success())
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

    fn get(&self, client: &Client, path: &str) -> Response {
        client.get(format!("{}{path}", self.base)).send().unwrap()
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn decode<T: serde::de::DeserializeOwned>(response: Response) -> T {
    let status = response.status();
    let text = response.text().unwrap();
    assert!(status.is_success(), "HTTP {status}: {text}");
    serde_json::from_str::<ApiResponse<T>>(&text)
        .unwrap_or_else(|error| panic!("响应格式错误: {error}: {text}"))
        .data
}

fn create_simple(
    server: &TestServer,
    admin: &Client,
    code: &str,
    key: &str,
) -> GoodsWithDefaultSkuDto {
    server.write(
        admin,
        Method::POST,
        "/api/v2/goods/with-default-sku",
        key,
        json!({
            "goods_code": code,
            "name": format!("{code} 物料"),
            "spec_base": "30枚/盒",
            "base_unit_name": "枚",
            "sku_code": format!("{code}-DEFAULT"),
            "conversion_rate": "1"
        }),
    )
}

#[test]
fn sku_legacy_product_bridge_http_is_idempotent_and_keeps_admin_legacy_permissions() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let created = create_simple(&server, &admin, "HTTP-BRIDGE-1", "http-bridge-goods-0001");
    let sku_path = format!("/api/v2/skus/{}/legacy-product", created.sku.id);

    let anonymous = server.client();
    assert_eq!(
        server.get(&anonymous, &sku_path).status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        server
            .write_response(
                &anonymous,
                Method::POST,
                &format!("{sku_path}/ensure"),
                "http-bridge-anonymous-0001",
                json!({}),
            )
            .status(),
        StatusCode::UNAUTHORIZED
    );

    let before: SkuLegacyProductDto = decode(server.get(&admin, &sku_path));
    assert!(!before.bound);
    assert_eq!(before.product_id, None);
    let ensured: SkuLegacyProductDto = server.write(
        &admin,
        Method::POST,
        &format!("{sku_path}/ensure"),
        "http-bridge-ensure-0001",
        json!({}),
    );
    assert!(ensured.bound);
    assert_eq!(ensured.sku_id, created.sku.id);
    assert!(ensured.product_id.is_some());
    assert_eq!(
        ensured.product_code.as_deref(),
        Some(created.sku.sku_code.to_uppercase().as_str())
    );
    let replayed: SkuLegacyProductDto = server.write(
        &admin,
        Method::POST,
        &format!("{sku_path}/ensure"),
        "http-bridge-ensure-0001",
        json!({}),
    );
    assert_eq!(replayed.product_id, ensured.product_id);
    let after: SkuLegacyProductDto = decode(server.get(&admin, &sku_path));
    assert_eq!(after.product_id, ensured.product_id);

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let pool = runtime
        .block_on(sqlx::SqlitePool::connect(
            server.process.database.to_str().unwrap(),
        ))
        .unwrap();
    runtime.block_on(async {
        let password_hash: String =
            sqlx::query_scalar("SELECT password_hash FROM users WHERE username='admin'")
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES (?1,?2,'bridge-sales',?3,'桥接销售员','sales',1)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(login.user.tenant_id.to_string())
        .bind(password_hash)
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });

    let sales = server.client();
    server.login(&sales, "bridge-sales");
    let sales_view: SkuLegacyProductDto = decode(server.get(&sales, &sku_path));
    assert_eq!(sales_view.product_id, ensured.product_id);
    let sales_replay: SkuLegacyProductDto = server.write(
        &sales,
        Method::POST,
        &format!("{sku_path}/ensure"),
        "http-bridge-sales-ensure-0001",
        json!({}),
    );
    assert_eq!(sales_replay.product_id, ensured.product_id);

    let product_id = ensured.product_id.unwrap();
    assert_eq!(
        server
            .write_response(
                &sales,
                Method::POST,
                &format!("/api/products/{product_id}/barcodes"),
                "http-bridge-sales-barcode-0001",
                json!({
                    "code_type": "supplier",
                    "code_value": "HTTP-BRIDGE-BARCODE-1",
                    "sku_id": created.sku.id,
                    "is_primary": false
                }),
            )
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        server
            .get(
                &sales,
                &format!("/api/price-strategies?sku_id={}", created.sku.id)
            )
            .status(),
        StatusCode::FORBIDDEN
    );

    let barcode: jxc_contracts::ProductBarcodeDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/products/{product_id}/barcodes"),
        "http-bridge-admin-barcode-0001",
        json!({
            "code_type": "supplier",
            "code_value": "HTTP-BRIDGE-BARCODE-2",
            "sku_id": created.sku.id,
            "is_primary": false
        }),
    );
    assert_eq!(barcode.sku_id, Some(created.sku.id));

    let alias: jxc_contracts::AliasDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/products/{product_id}/aliases"),
        "http-bridge-admin-alias-0001",
        json!({ "name": "HTTP 桥接别名", "alias_type": "name" }),
    );
    let aliases: Page<jxc_contracts::AliasDto> = decode(server.get(
        &admin,
        &format!(
            "/api/products/{product_id}/aliases?goods_id={}&limit=100&offset=0",
            created.goods.id
        ),
    ));
    assert_eq!(aliases.total, 1);
    assert_eq!(aliases.items[0].id, alias.id);

    let partner_link: jxc_contracts::ProductPartnerLinkDto = server.write(
        &admin,
        Method::POST,
        "/api/product-partner-links",
        "http-bridge-partner-link-0001",
        json!({
            "product_id": product_id,
            "partner_id": null,
            "partner_role": "supplier",
            "product_name": "HTTP 供应商商品名",
            "product_code": "SUP-HTTP-BRIDGE-1"
        }),
    );
    let links: Page<jxc_contracts::ProductPartnerLinkDto> = decode(server.get(
        &admin,
        &format!(
            "/api/product-partner-links?product_id={product_id}&role=supplier&limit=50&offset=0"
        ),
    ));
    assert_eq!(links.total, 1);
    assert_eq!(links.items[0].goods_id, Some(created.goods.id));
    let updated_link: jxc_contracts::ProductPartnerLinkDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/product-partner-links/{}", partner_link.id),
        "http-bridge-partner-link-0002",
        json!({
            "product_id": product_id,
            "partner_id": null,
            "partner_role": "supplier",
            "product_name": "HTTP 供应商商品名（更新）",
            "product_code": "SUP-HTTP-BRIDGE-1",
            "active": true
        }),
    );
    assert_eq!(updated_link.product_id, product_id);
    assert_eq!(
        updated_link.product_name.as_deref(),
        Some("HTTP 供应商商品名（更新）")
    );

    let other_sku: SkuDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/skus",
        "http-bridge-other-sku-0001",
        json!({
            "goods_id": created.goods.id,
            "sku_code": "HTTP-BRIDGE-OTHER",
            "unit_name": "枚",
            "conversion_rate": "1",
            "active": true
        }),
    );
    let mismatched = server.write_response(
        &admin,
        Method::POST,
        &format!("/api/products/{product_id}/barcodes"),
        "http-bridge-mismatch-barcode-0001",
        json!({
            "code_type": "supplier",
            "code_value": "HTTP-BRIDGE-BARCODE-3",
            "sku_id": other_sku.id,
            "is_primary": false
        }),
    );
    assert_eq!(mismatched.status(), StatusCode::BAD_REQUEST);

    let strategies: Vec<jxc_contracts::PriceStrategyDto> = decode(server.get(
        &admin,
        &format!("/api/price-strategies?sku_id={}", created.sku.id),
    ));
    assert!(strategies.is_empty());
}

#[test]
fn goods_and_sku_http_workflow_idempotency_search_permissions_and_deactivation() {
    let server = TestServer::start();
    let admin = server.client();
    let _admin_login = server.login(&admin, "admin");

    let created = create_simple(&server, &admin, "HTTP-GOODS-1", "http-simple-key-0001");
    assert_eq!(created.sku.goods_id, created.goods.id);
    assert_eq!(created.sku.conversion_rate, "1.000000");
    assert!(
        created.goods.base_unit_id.is_some(),
        "手工单位应自动建档并关联"
    );
    let replay = create_simple(&server, &admin, "HTTP-GOODS-1", "http-simple-key-0001");
    assert_eq!(replay.goods.id, created.goods.id);
    assert_eq!(replay.sku.id, created.sku.id);

    for index in 2..=3 {
        create_simple(
            &server,
            &admin,
            &format!("HTTP-GOODS-{index}"),
            &format!("http-simple-key-{index:04}"),
        );
    }
    let page: Page<GoodsDto> = decode(server.get(
        &admin,
        "/api/v2/goods/search?keyword=HTTP-GOODS&limit=2&offset=0",
    ));
    assert_eq!(page.total, 3);
    assert_eq!(page.items.len(), 2);
    let second: Page<GoodsDto> = decode(server.get(
        &admin,
        "/api/v2/goods/search?keyword=HTTP-GOODS&limit=2&offset=2",
    ));
    assert_eq!(second.items.len(), 1);
    assert!(server.get(&admin, "/api/v2/goods/search?limit=0").status() == StatusCode::BAD_REQUEST);

    let mut update = json!({
        "name": "已编辑物料",
        "spec_base": "新规格",
        "base_unit_name": "枚",
        "flags": { "purchase_allowed": true, "sales_allowed": true, "track_inventory": true },
        "active": true
    });
    let updated: GoodsDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/v2/goods/{}", created.goods.id),
        "http-goods-update-0001",
        update.clone(),
    );
    assert_eq!(updated.name, "已编辑物料");
    assert_eq!(updated.spec_base.as_deref(), Some("新规格"));
    let later_update: GoodsDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/v2/goods/{}", created.goods.id),
        "http-goods-update-0002",
        json!({
            "name": "后续修改",
            "spec_base": "新规格",
            "base_unit_name": "枚",
            "flags": { "purchase_allowed": true, "sales_allowed": true, "track_inventory": true },
            "active": true
        }),
    );
    assert_eq!(later_update.name, "后续修改");
    update["name"] = json!("重放不应覆盖");
    let replayed: GoodsDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/v2/goods/{}", created.goods.id),
        "http-goods-update-0001",
        update,
    );
    assert_eq!(replayed.name, "已编辑物料", "旧键必须返回首次响应快照");

    let extra_sku: SkuDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/skus",
        "http-sku-create-0001",
        json!({
            "goods_id": created.goods.id,
            "sku_code": "HTTP-BOX-30",
            "unit_name": "箱",
            "conversion_rate": "30",
            "package_spec": "30枚/箱",
            "barcode": "6900000000001"
        }),
    );
    assert_eq!(extra_sku.conversion_rate, "30.000000");
    let edited_sku: SkuDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/v2/skus/{}", extra_sku.id),
        "http-sku-update-0001",
        json!({
            "unit_name": "箱",
            "conversion_rate": "30",
            "package_spec": "30枚/箱（新）",
            "barcode": "6900000000002",
            "active": true
        }),
    );
    assert_eq!(edited_sku.package_spec.as_deref(), Some("30枚/箱（新）"));
    assert_eq!(edited_sku.barcode.as_deref(), Some("6900000000002"));

    // 未认证请求必须在进入用例前被拒绝；已认证角色的主数据写权限由领域服务单测覆盖。
    let anonymous = server.client();
    let unauthorized = server.write_response(
        &anonymous,
        Method::POST,
        "/api/v2/goods/with-default-sku",
        "http-anonymous-forbidden-0001",
        json!({ "goods_code": "NO-AUTH", "name": "未登录", "base_unit_name": "个" }),
    );
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let warehouse: jxc_contracts::WarehouseDto = server.write(
        &admin,
        Method::POST,
        "/api/warehouses",
        "http-goods-warehouse-0001",
        json!({ "code": "GOODS-W", "name": "物料停用测试仓" }),
    );
    let bill: jxc_contracts::StockBillDto = server.write(
        &admin,
        Method::POST,
        "/api/stock-bills",
        "http-goods-draft-bill-0001",
        json!({
            "bill_type": "other_out",
            "warehouse_id": warehouse.id,
            "lines": [{ "sku_id": created.sku.id, "quantity": "1" }]
        }),
    );
    let impact: jxc_contracts::DeactivationImpactDto = decode(server.get(
        &admin,
        &format!("/api/v2/goods/{}/deactivation-impact", created.goods.id),
    ));
    assert!(impact.blocked);
    assert_eq!(impact.open_stock_bill_count, 1);
    assert!(impact.open_stock_bills.contains(&bill.bill_no));

    let blocked = server.write_response(
        &admin,
        Method::PUT,
        &format!("/api/v2/goods/{}", created.goods.id),
        "http-goods-deactivate-blocked-0001",
        json!({
            "name": "后续修改",
            "spec_base": "新规格",
            "base_unit_name": "枚",
            "flags": { "purchase_allowed": true, "sales_allowed": true, "track_inventory": true },
            "active": false
        }),
    );
    assert_eq!(blocked.status(), StatusCode::CONFLICT);
    let error_text = blocked.text().unwrap();
    let error: jxc_contracts::ApiError = serde_json::from_str(&error_text)
        .unwrap_or_else(|error| panic!("错误响应格式错误: {error}: {error_text}"));
    assert!(
        error.message.contains(&bill.bill_no),
        "停用冲突应包含真实单号：{}",
        error.message
    );

    let voided: jxc_contracts::StockBillDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/stock-bills/{}/void", bill.id),
        "http-goods-bill-void-0001",
        json!({}),
    );
    assert_eq!(voided.status, "void");
    let deactivated: GoodsDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/v2/goods/{}", created.goods.id),
        "http-goods-deactivate-ok-0001",
        json!({
            "name": "后续修改",
            "spec_base": "新规格",
            "base_unit_name": "枚",
            "flags": { "purchase_allowed": true, "sales_allowed": true, "track_inventory": true },
            "active": false
        }),
    );
    assert!(!deactivated.active);
    let skus: Vec<SkuDto> = decode(server.get(
        &admin,
        &format!("/api/v2/skus?goods_id={}", created.goods.id),
    ));
    assert!(
        skus.iter().all(|sku| sku.active),
        "停用物料不得级联停用 SKU"
    );
}

#[test]
fn sku_scale_code_http_creates_legacy_binding_and_audits_plu() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let created = create_simple(
        &server,
        &admin,
        "HTTP-SCALE-SKU",
        "http-scale-sku-create-0001",
    );

    let device: ScaleDeviceDto = server.write(
        &admin,
        Method::POST,
        "/api/scale-devices",
        "http-scale-device-create-0001",
        json!({
            "code": "HTTP-SCALE-1",
            "name": "HTTP 审计秤",
            "barcode_prefix": "22",
            "plu_length": 5,
            "value_kind": "weight",
            "value_digits": 5,
            "value_decimal_places": 3,
            "check_digit": false
        }),
    );
    let path = format!("/api/v2/skus/{}/scale-codes", created.sku.id);
    let mut code: ProductScaleCodeDto = server.write(
        &admin,
        Method::POST,
        &path,
        "http-sku-plu-create-0001",
        json!({"scale_device_id": device.id, "plu": "42"}),
    );
    assert_eq!(code.plu, "00042");
    assert_eq!(code.sku_id, Some(created.sku.id));
    assert_eq!(code.sku_code.as_deref(), Some("HTTP-SCALE-SKU-DEFAULT"));
    assert_eq!(code.goods_name.as_deref(), Some("HTTP-SCALE-SKU 物料"));

    let legacy: SkuLegacyProductDto = decode(server.get(
        &admin,
        &format!("/api/v2/skus/{}/legacy-product", created.sku.id),
    ));
    assert!(legacy.bound, "first PLU save must explicitly create bridge");

    let list: Vec<ProductScaleCodeDto> = decode(server.get(&admin, &path));
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, code.id);

    code = server.write(
        &admin,
        Method::PUT,
        &format!("{path}/{}", code.id),
        "http-sku-plu-update-0001",
        json!({"plu": "43", "active": false}),
    );
    assert_eq!(code.plu, "00043");
    assert!(!code.active);
    server.write::<serde_json::Value>(
        &admin,
        Method::DELETE,
        &format!("{path}/{}", code.id),
        "http-sku-plu-delete-0001",
        json!({}),
    );
    let after_delete: Vec<ProductScaleCodeDto> = decode(server.get(&admin, &path));
    assert!(after_delete.is_empty());

    let page: Page<MasterDataAuditLogDto> = decode(server.get(
        &admin,
        &format!(
            "/api/v2/master-data-audits?target_type=product_scale_code&target_id={}&limit=20&offset=0",
            code.id
        ),
    ));
    assert_eq!(page.total, 3, "create, update/deactivate, delete");
    assert!(page.items.iter().any(|log| log.operate_type == "create"));
    assert!(
        page.items
            .iter()
            .any(|log| log.operate_type == "deactivate")
    );
    assert!(page.items.iter().any(|log| log.operate_type == "delete"));
    assert_eq!(
        page.items[0].operator_user_id,
        Some(login.user.id),
        "audit must use authenticated actor"
    );
}

#[test]
fn legacy_create_and_name_unit_active_sync_through_real_http_api() {
    let server = TestServer::start();
    let admin = server.client();
    let _login = server.login(&admin, "admin");

    let created: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "http-legacy-create-shared-0001",
        json!({
            "sku": "HTTP-OLD-CREATE-SHARED",
            "name": "HTTP 创建即共享",
            "specification": "HTTP 基本规格",
            "unit": "枚",
            "category_id": null,
            "attributes": {
                "purchase_allowed": true,
                "sales_allowed": true,
                "production_consumable": false,
                "manufactured": false,
                "track_inventory": true,
                "allow_negative_stock": false,
                "tax_rate": "0",
                "reference_purchase_price": "12.34",
                "reference_sale_price": "15.67"
            },
            "image_url": null,
            "create_shared_goods": true
        }),
    );
    assert_eq!(created.name, "HTTP 创建即共享");
    assert_eq!(created.unit, "枚");
    assert_eq!(created.specification.as_deref(), Some("HTTP 基本规格"));
    let bindings: Vec<jxc_contracts::ProductSkuBindingDto> =
        decode(server.get(&admin, "/api/v2/product-sku-bindings"));
    let binding = bindings
        .into_iter()
        .find(|item| item.product_id == created.id)
        .expect("新建商品应立即建立默认 SKU 绑定");
    let sku: SkuDto = decode(server.get(&admin, &format!("/api/v2/skus/{}", binding.sku_id)));
    let goods: GoodsDto = decode(server.get(&admin, &format!("/api/v2/goods/{}", sku.goods_id)));
    assert_eq!(goods.name, "HTTP 创建即共享");
    assert_eq!(goods.base_unit_name, "枚");
    assert_eq!(
        goods.reference_purchase_price,
        Some("12.34".parse().unwrap())
    );

    let replayed: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "http-legacy-create-shared-0001",
        json!({
            "sku": "HTTP-OLD-CREATE-SHARED",
            "name": "重放不得覆盖",
            "specification": null,
            "unit": "箱",
            "create_shared_goods": true
        }),
    );
    assert_eq!(replayed.id, created.id);
    assert_eq!(replayed.name, "HTTP 创建即共享");

    let updated: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/products/{}", created.id),
        "http-legacy-name-unit-active-0001",
        json!({
            "name": "HTTP 共享新名称",
            "specification": created.specification,
            "unit": "箱",
            "active": true,
            "category_id": created.category_id,
            "attributes": created.attributes,
            "image_url": created.image_url,
            "sync_to_goods": true,
            "sync_goods_fields": ["name", "unit"]
        }),
    );
    assert_eq!(updated.name, "HTTP 共享新名称");
    assert_eq!(updated.unit, "箱");
    let goods: GoodsDto = decode(server.get(&admin, &format!("/api/v2/goods/{}", sku.goods_id)));
    assert_eq!(goods.name, "HTTP 共享新名称");
    assert_eq!(goods.base_unit_name, "箱");
    let sku_after: SkuDto = decode(server.get(&admin, &format!("/api/v2/skus/{}", sku.id)));
    assert_eq!(sku_after.unit_name, "箱");

    let detail: jxc_contracts::ProductDto =
        decode(server.get(&admin, &format!("/api/products/{}", created.id)));
    assert_eq!(detail.name, "HTTP 共享新名称");
    assert_eq!(detail.unit, "箱");
    let page: Page<jxc_contracts::ProductDto> = decode(server.get(
        &admin,
        "/api/products?keyword=HTTP-OLD-CREATE-SHARED&limit=20&offset=0",
    ));
    assert_eq!(page.items[0].name, "HTTP 共享新名称");
    assert_eq!(page.items[0].unit, "箱");
    for keyword in ["HTTP 共享新名称", "HTTP 基本规格", "HTTP 创建即共享"] {
        let searched: Page<jxc_contracts::ProductDto> = decode(server.get(
            &admin,
            &format!(
                "/api/products?keyword={}&limit=20&offset=0",
                serde_json::to_string(keyword)
                    .unwrap()
                    .trim_matches('"')
                    .replace(' ', "%20")
            ),
        ));
        assert_eq!(searched.total, 1, "应能按 {keyword} 检索到旧商品");
        assert_eq!(searched.items[0].id, created.id);
    }

    let deactivated: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/products/{}", created.id),
        "http-legacy-name-unit-active-0002",
        json!({
            "name": updated.name,
            "specification": updated.specification,
            "unit": updated.unit,
            "active": false,
            "category_id": updated.category_id,
            "attributes": updated.attributes,
            "image_url": updated.image_url,
            "sync_to_goods": true,
            "sync_goods_fields": ["active"]
        }),
    );
    assert!(!deactivated.active);
    let goods: GoodsDto = decode(server.get(&admin, &format!("/api/v2/goods/{}", sku.goods_id)));
    assert!(!goods.active);
    let detail: jxc_contracts::ProductDto =
        decode(server.get(&admin, &format!("/api/products/{}", created.id)));
    assert!(!detail.active);

    let deleted: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::DELETE,
        &format!("/api/products/{}", created.id),
        "http-legacy-delete-sync-active-0001",
        json!({}),
    );
    assert!(!deleted.active);
}

#[test]
fn bound_product_detail_keeps_legacy_image_and_attributes_until_explicit_sync() {
    let server = TestServer::start();
    let admin = server.client();
    let _login = server.login(&admin, "admin");

    // 创建时图片/参考价会同时带入 goods，作为双轨的共同起点。
    let created: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "http-dual-track-create-0001",
        json!({
            "sku": "HTTP-DUAL-TRACK-1",
            "name": "双轨测试商品",
            "specification": "旧规格",
            "unit": "枚",
            "category_id": null,
            "image_url": "data:image/png;base64,TEVHQUNZ",
            "attributes": {
                "purchase_allowed": true,
                "sales_allowed": true,
                "production_consumable": false,
                "manufactured": false,
                "track_inventory": true,
                "allow_negative_stock": false,
                "tax_rate": "0",
                "reference_purchase_price": "10.00",
                "reference_sale_price": "12.00"
            },
            "create_shared_goods": true
        }),
    );
    let bindings: Vec<jxc_contracts::ProductSkuBindingDto> =
        decode(server.get(&admin, "/api/v2/product-sku-bindings"));
    let binding = bindings
        .into_iter()
        .find(|item| item.product_id == created.id)
        .unwrap();
    let sku: SkuDto = decode(server.get(&admin, &format!("/api/v2/skus/{}", binding.sku_id)));
    let goods_path = format!("/api/v2/goods/{}", sku.goods_id);
    let goods: GoodsDto = decode(server.get(&admin, &goods_path));

    // 直接更新共享 goods：名称/规格/图片/参考价变化，但不经过旧商品写接口。
    let mut updated_goods = serde_json::to_value(&goods).unwrap();
    updated_goods["name"] = json!("物料侧新名称");
    updated_goods["spec_base"] = json!("物料侧新规格");
    updated_goods["image_url"] = json!("data:image/png;base64,TkVXU0hBUkVk");
    updated_goods["reference_purchase_price"] = json!("20.00");
    updated_goods["reference_sale_price"] = json!("25.00");
    let goods_updated: GoodsDto = server.write(
        &admin,
        Method::PUT,
        &goods_path,
        "http-dual-track-goods-update-0001",
        updated_goods,
    );
    assert_eq!(goods_updated.name, "物料侧新名称");

    // 旧商品 GET：共享字段覆盖，legacy image_url/attributes 仍是旧存储值。
    let legacy_path = format!("/api/products/{}", created.id);
    let detail: jxc_contracts::ProductDto = decode(server.get(&admin, &legacy_path));
    assert_eq!(detail.name, "物料侧新名称");
    assert_eq!(detail.specification.as_deref(), Some("物料侧新规格"));
    assert_eq!(
        detail.image_url.as_deref(),
        Some("data:image/png;base64,TEVHQUNZ"),
        "未显式同步时，旧商品 DTO 的 image_url 必须保留 legacy 存储"
    );
    assert_eq!(
        detail.attributes.reference_purchase_price,
        Some("10.00".parse().unwrap())
    );
    assert_eq!(
        detail.attributes.reference_sale_price,
        Some("12.00".parse().unwrap())
    );

    // 旧客户端省略 sync_to_goods：只写 legacy 字段，不回写共享 goods。
    let legacy_only: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::PUT,
        &legacy_path,
        "http-dual-track-legacy-only-0001",
        json!({
            "name": detail.name,
            "specification": detail.specification,
            "unit": detail.unit,
            "active": detail.active,
            "category_id": detail.category_id,
            "attributes": {
                "purchase_allowed": true,
                "sales_allowed": true,
                "production_consumable": false,
                "manufactured": false,
                "track_inventory": true,
                "allow_negative_stock": false,
                "tax_rate": "0",
                "reference_purchase_price": "30.00",
                "reference_sale_price": "35.00"
            },
            "image_url": "data:image/png;base64,TEVHQUNZTI5F",
            "sync_to_goods": false
        }),
    );
    assert_eq!(
        legacy_only.image_url.as_deref(),
        Some("data:image/png;base64,TEVHQUNZTI5F")
    );
    let goods_after_legacy: GoodsDto = decode(server.get(&admin, &goods_path));
    assert_eq!(
        goods_after_legacy.image_url.as_deref(),
        Some("data:image/png;base64,TkVXU0hBUkVk"),
        "sync_to_goods=false 不得把旧图片回写 goods"
    );
    assert_eq!(
        goods_after_legacy.reference_purchase_price,
        Some("20.00".parse().unwrap()),
        "sync_to_goods=false 不得把旧参考价回写 goods"
    );

    // 新 Web 的字段级同步：只提交图片与参考价，共享名称/规格保持物料侧并发值。
    let shared_sync: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::PUT,
        &legacy_path,
        "http-dual-track-explicit-sync-0001",
        json!({
            "name": goods_after_legacy.name,
            "specification": goods_after_legacy.spec_base,
            "unit": goods_after_legacy.base_unit_name,
            "active": goods_after_legacy.active,
            "category_id": goods_after_legacy.category_id,
            "attributes": legacy_only.attributes,
            "image_url": "data:image/png;base64,UkVTWU5DSU5HRk9UTw==",
            "sync_to_goods": true,
            "sync_goods_fields": ["image_url", "reference_purchase_price", "reference_sale_price"]
        }),
    );
    assert_eq!(shared_sync.name, "物料侧新名称");
    let goods_final: GoodsDto = decode(server.get(&admin, &goods_path));
    assert_eq!(
        goods_final.image_url.as_deref(),
        Some("data:image/png;base64,UkVTWU5DSU5HRk9UTw==")
    );
    assert_eq!(
        goods_final.reference_purchase_price,
        Some("30.00".parse().unwrap())
    );
    assert_eq!(
        goods_final.reference_sale_price,
        Some("35.00".parse().unwrap())
    );
    assert_eq!(goods_final.name, "物料侧新名称");
    assert_eq!(goods_final.spec_base.as_deref(), Some("物料侧新规格"));
}

#[test]
fn deleting_one_of_two_legacy_products_sharing_goods_keeps_shared_goods_and_other_product() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");

    let first: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "http-shared-delete-first-0001",
        json!({
            "sku": "HTTP-SHARED-DELETE-1",
            "name": "共享商品一",
            "unit": "枚",
            "create_shared_goods": true
        }),
    );
    let bindings: Vec<jxc_contracts::ProductSkuBindingDto> =
        decode(server.get(&admin, "/api/v2/product-sku-bindings"));
    let first_binding = bindings
        .into_iter()
        .find(|item| item.product_id == first.id)
        .unwrap();

    // 第二个旧商品先以兼容模式创建（不自动建 goods），再显式绑定到同一 SKU。
    let second: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "http-shared-delete-second-0001",
        json!({
            "sku": "HTTP-SHARED-DELETE-2",
            "name": "共享商品二",
            "unit": "枚",
            "create_shared_goods": false
        }),
    );
    let first_sku: SkuDto =
        decode(server.get(&admin, &format!("/api/v2/skus/{}", first_binding.sku_id)));
    let second_sku: SkuDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/skus",
        "http-shared-delete-second-sku-0001",
        json!({
            "goods_id": first_sku.goods_id,
            "sku_code": "HTTP-SHARED-DELETE-SKU-2",
            "unit_name": "枚",
            "conversion_rate": "1"
        }),
    );
    let shared_binding: jxc_contracts::ProductSkuBindingDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/product-sku-bindings",
        "http-shared-delete-bind-second-0001",
        json!({ "product_id": second.id, "sku_id": second_sku.id }),
    );
    assert_eq!(shared_binding.sku_id, second_sku.id);

    let sku: SkuDto = first_sku.clone();
    let goods_path = format!("/api/v2/goods/{}", sku.goods_id);
    let goods_before: GoodsDto = decode(server.get(&admin, &goods_path));
    assert!(goods_before.active);

    let deleted: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::DELETE,
        &format!("/api/products/{}", first.id),
        "http-shared-delete-first-key-0001",
        json!({}),
    );
    assert!(!deleted.active, "被删除的旧商品自身应停用");

    let other: jxc_contracts::ProductDto =
        decode(server.get(&admin, &format!("/api/products/{}", second.id)));
    assert!(other.active, "另一个旧商品不得被连带停用");
    let goods_after: GoodsDto = decode(server.get(&admin, &goods_path));
    assert!(
        goods_after.active,
        "仍被其他旧商品使用的共享 goods 不得停用"
    );
    assert_eq!(goods_after.name, goods_before.name);
    let sku_after: SkuDto =
        decode(server.get(&admin, &format!("/api/v2/skus/{}", first_binding.sku_id)));
    assert!(sku_after.active, "首个共享 SKU 不得被连带停用");
    let second_sku_after: SkuDto =
        decode(server.get(&admin, &format!("/api/v2/skus/{}", second_sku.id)));
    assert!(second_sku_after.active, "另一个商品的 SKU 不得被连带停用");

    let bindings_after: Vec<jxc_contracts::ProductSkuBindingDto> =
        decode(server.get(&admin, "/api/v2/product-sku-bindings"));
    assert!(
        bindings_after
            .iter()
            .any(|item| item.product_id == second.id && item.sku_id == second_sku.id),
        "其他商品的绑定必须保留"
    );

    // 其他旧商品曾以 sync_to_goods=false 单独停用过；它的绑定仍引用共享
    // goods，因此后续删除第三个商品时仍不得删除/停用共享 goods。
    let second_body = json!({
        "name": second.name,
        "specification": second.specification,
        "unit": second.unit,
        "active": false,
        "category_id": second.category_id,
        "attributes": second.attributes,
        "image_url": second.image_url,
        "sync_to_goods": false,
        "sync_goods_fields": null
    });
    let deactivated_second: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/products/{}", second.id),
        "http-shared-delete-second-inactive-0001",
        second_body,
    );
    assert!(deactivated_second.active, "绑定商品的展示状态跟随 goods");

    let third: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "http-shared-delete-third-0001",
        json!({
            "sku": "HTTP-SHARED-DELETE-3",
            "name": "共享商品三",
            "unit": "枚",
            "create_shared_goods": false
        }),
    );
    let third_sku: SkuDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/skus",
        "http-shared-delete-third-sku-0001",
        json!({
            "goods_id": first_sku.goods_id,
            "sku_code": "HTTP-SHARED-DELETE-SKU-3",
            "unit_name": "枚",
            "conversion_rate": "1"
        }),
    );
    server.write::<jxc_contracts::ProductSkuBindingDto>(
        &admin,
        Method::POST,
        "/api/v2/product-sku-bindings",
        "http-shared-delete-bind-third-0001",
        json!({ "product_id": third.id, "sku_id": third_sku.id }),
    );
    let deleted_third: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::DELETE,
        &format!("/api/products/{}", third.id),
        "http-shared-delete-third-key-0001",
        json!({}),
    );
    assert!(!deleted_third.active);
    let goods_after_third: GoodsDto = decode(server.get(&admin, &goods_path));
    assert!(
        goods_after_third.active,
        "其他商品即使 legacy active=false，其绑定仍保护共享 goods"
    );

    // 删除入口必须在任何解绑/停用副作用之前完成管理员校验。
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let pool = runtime
        .block_on(sqlx::SqlitePool::connect(
            server.process.database.to_str().unwrap(),
        ))
        .unwrap();
    runtime.block_on(async {
        let password_hash: String =
            sqlx::query_scalar("SELECT password_hash FROM users WHERE username='admin'")
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES (?1,?2,'shared-delete-sales',?3,'删除销售员','sales',1)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(login.user.tenant_id.to_string())
        .bind(password_hash)
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });
    let sales = server.client();
    server.login(&sales, "shared-delete-sales");
    assert_eq!(
        server
            .write_response(
                &sales,
                Method::DELETE,
                &format!("/api/products/{}", second.id),
                "http-shared-delete-forbidden-0001",
                json!({}),
            )
            .status(),
        StatusCode::FORBIDDEN
    );
    let second_after_forbidden: jxc_contracts::ProductDto =
        decode(server.get(&admin, &format!("/api/products/{}", second.id)));
    assert!(second_after_forbidden.active);
    let bindings_after_forbidden: Vec<jxc_contracts::ProductSkuBindingDto> =
        decode(server.get(&admin, "/api/v2/product-sku-bindings"));
    assert!(
        bindings_after_forbidden
            .iter()
            .any(|item| item.product_id == second.id && item.sku_id == second_sku.id),
        "403 请求不得解绑仍受保护的其他商品"
    );
}

#[test]
fn legacy_product_update_explicitly_syncs_bound_goods_and_uses_sku_plu_scope() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let product: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::POST,
        "/api/products",
        "http-legacy-shared-product-create",
        json!({
            "sku": "HTTP-LEGACY-SHARED",
            "name": "旧共享入口",
            "specification": "旧规格",
            "unit": "件",
            "image_url": null
        }),
    );
    let binding: jxc_contracts::ProductSkuBindingDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/product-sku-bindings/ensure-default",
        "http-legacy-shared-ensure-default",
        json!({ "product_id": product.id }),
    );
    let sku: SkuDto = decode(server.get(&admin, &format!("/api/v2/skus/{}", binding.sku_id)));
    let before: GoodsDto = decode(server.get(&admin, &format!("/api/v2/goods/{}", sku.goods_id)));

    // 旧客户端默认不反向覆盖共享物料。
    let legacy_body = json!({
        "name": product.name,
        "specification": "旧客户端历史规格",
        "unit": product.unit,
        "active": true,
        "category_id": null,
        "attributes": product.attributes,
        "image_url": "data:image/png;base64,L...",
        "sync_to_goods": false
    });
    let _: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/products/{}", product.id),
        "http-legacy-no-goods-sync",
        legacy_body,
    );
    let after_no_sync: GoodsDto =
        decode(server.get(&admin, &format!("/api/v2/goods/{}", sku.goods_id)));
    assert_eq!(after_no_sync.spec_base, before.spec_base);
    assert_eq!(after_no_sync.image_url, before.image_url);

    let mut attributes = product.attributes.clone();
    attributes.reference_purchase_price = None;
    attributes.reference_sale_price = None;
    let updated: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/products/{}", product.id),
        "http-legacy-goods-sync-0001",
        json!({
            "name": "旧共享入口",
            "specification": "旧页同步新规格",
            "unit": product.unit,
            "active": true,
            "category_id": before.category_id,
            "attributes": attributes,
            "image_url": "data:image/png;base64,TEVHQUNZX1NIQVJF",
            "sync_to_goods": true
        }),
    );
    assert_eq!(updated.specification.as_deref(), Some("旧页同步新规格"));
    let legacy_page: Page<jxc_contracts::ProductDto> = decode(server.get(
        &admin,
        "/api/products?keyword=HTTP-LEGACY-SHARED&limit=20&offset=0",
    ));
    assert_eq!(legacy_page.items.len(), 1);
    assert_eq!(
        legacy_page.items[0].specification.as_deref(),
        Some("旧页同步新规格"),
        "旧商品列表也应显示绑定物料的规格"
    );
    let goods: GoodsDto = decode(server.get(&admin, &format!("/api/v2/goods/{}", sku.goods_id)));
    assert_eq!(goods.spec_base.as_deref(), Some("旧页同步新规格"));
    assert_eq!(
        goods.image_url.as_deref(),
        Some("data:image/png;base64,TEVHQUNZX1NIQVJF")
    );
    let audits: Page<MasterDataAuditLogDto> = decode(server.get(
        &admin,
        &format!(
            "/api/v2/master-data-audits?target_type=goods&target_id={}&limit=20&offset=0",
            goods.id
        ),
    ));
    assert!(audits.items.iter().any(|log| {
        log.operator_user_id == Some(login.user.id)
            && log.changes.iter().any(|change| change.field == "spec_base")
    }));

    // 已绑定物料的规格被清空后，列表必须返回 NULL，不能回退到旧商品残留规格。
    let stale: jxc_contracts::ProductDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/products/{}", product.id),
        "http-legacy-stale-spec-no-sync",
        json!({
            "name": updated.name,
            "specification": "旧商品残留规格",
            "unit": updated.unit,
            "active": updated.active,
            "category_id": updated.category_id,
            "attributes": updated.attributes,
            "image_url": updated.image_url,
            "sync_to_goods": false
        }),
    );
    assert_eq!(
        stale.specification, updated.specification,
        "详情必须以绑定物料为准，不返回旧商品残留规格"
    );
    let cleared: GoodsDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/v2/goods/{}", goods.id),
        "http-legacy-clear-shared-spec",
        json!({
            "name": goods.name,
            "spec_base": null,
            "image_url": goods.image_url,
            "base_unit_id": goods.base_unit_id,
            "base_unit_name": goods.base_unit_name,
            "category_id": goods.category_id,
            "reference_purchase_price": goods.reference_purchase_price,
            "reference_sale_price": goods.reference_sale_price,
            "flags": goods.flags,
            "active": goods.active
        }),
    );
    assert_eq!(cleared.spec_base, None);
    let legacy_page: Page<jxc_contracts::ProductDto> = decode(server.get(
        &admin,
        "/api/products?keyword=HTTP-LEGACY-SHARED&limit=20&offset=0",
    ));
    assert_eq!(
        legacy_page.items[0].specification, None,
        "已绑定但共享规格为 NULL 与未绑定必须区分"
    );
    let invalid_fields = server.write_response(
        &admin,
        Method::PUT,
        &format!("/api/products/{}", product.id),
        "http-legacy-invalid-sync-fields",
        json!({
            "name": product.name,
            "specification": null,
            "unit": product.unit,
            "active": product.active,
            "category_id": null,
            "attributes": product.attributes,
            "image_url": null,
            "sync_to_goods": true,
            "sync_goods_fields": ["not_a_supported_field"]
        }),
    );
    assert_eq!(invalid_fields.status(), StatusCode::BAD_REQUEST);

    let device: ScaleDeviceDto = server.write(
        &admin,
        Method::POST,
        "/api/scale-devices",
        "http-legacy-shared-scale-device",
        json!({
            "code": "HTTP-LEGACY-SCALE", "name": "旧 URL 兼容秤", "barcode_prefix": "22",
            "plu_length": 5, "value_kind": "weight", "value_digits": 5,
            "value_decimal_places": 3, "check_digit": false
        }),
    );
    let old_path = format!("/api/products/{}/scale-codes", product.id);
    let code: ProductScaleCodeDto = server.write(
        &admin,
        Method::POST,
        &old_path,
        "http-legacy-old-url-plu-create",
        json!({ "scale_device_id": device.id, "plu": "52" }),
    );
    assert_eq!(code.sku_id, Some(sku.id));
    assert_eq!(code.sku_code.as_deref(), Some(sku.sku_code.as_str()));
    let listed: Vec<ProductScaleCodeDto> = decode(server.get(&admin, &old_path));
    assert_eq!(listed.len(), 1);
    let changed: ProductScaleCodeDto = server.write(
        &admin,
        Method::PUT,
        &format!("{old_path}/{}", code.id),
        "http-legacy-old-url-plu-update",
        json!({ "plu": "53", "active": false }),
    );
    assert_eq!(changed.plu, "00053");
    assert!(!changed.active);
    server.write::<serde_json::Value>(
        &admin,
        Method::DELETE,
        &format!("{old_path}/{}", code.id),
        "http-legacy-old-url-plu-delete",
        json!({}),
    );
    let after_delete: Vec<ProductScaleCodeDto> = decode(server.get(&admin, &old_path));
    assert!(after_delete.is_empty());
}

#[test]
fn legacy_product_category_filter_uses_bound_goods_and_descendants() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");
    let old_category: jxc_contracts::CategoryDto = server.write(
        &admin,
        Method::POST,
        "/api/product-categories",
        "http-category-old",
        json!({"kind":"product","code":"OLD-CAT","name":"旧商品分类"}),
    );
    let goods_category: jxc_contracts::CategoryDto = server.write(
        &admin,
        Method::POST,
        "/api/product-categories",
        "http-category-goods-parent",
        json!({"kind":"product","code":"GOODS-PARENT","name":"物料父分类"}),
    );
    let child_category: jxc_contracts::CategoryDto = server.write(
        &admin,
        Method::POST,
        "/api/product-categories",
        "http-category-goods-child",
        json!({
            "kind":"product","parent_id":goods_category.id,
            "code":"GOODS-CHILD","name":"物料子分类"
        }),
    );

    let create_product = |code: &str, category_id: Uuid, key: &str| {
        let product: jxc_contracts::ProductDto = server.write(
            &admin,
            Method::POST,
            "/api/products",
            key,
            json!({
                "sku": code, "name": code, "specification": "旧规格",
                "unit": "件", "category_id": category_id
            }),
        );
        product
    };
    let bound = create_product("HTTP-CAT-BOUND", old_category.id, "http-cat-bound-product");
    let unbound = create_product(
        "HTTP-CAT-UNBOUND",
        old_category.id,
        "http-cat-unbound-product",
    );
    let cleared = create_product(
        "HTTP-CAT-CLEARED",
        old_category.id,
        "http-cat-cleared-product",
    );
    for (product, key) in [
        (&bound, "http-cat-bound-ensure"),
        (&cleared, "http-cat-cleared-ensure"),
    ] {
        let binding: jxc_contracts::ProductSkuBindingDto = server.write(
            &admin,
            Method::POST,
            "/api/v2/product-sku-bindings/ensure-default",
            key,
            json!({"product_id": product.id}),
        );
        let sku: SkuDto = decode(server.get(&admin, &format!("/api/v2/skus/{}", binding.sku_id)));
        let goods: GoodsDto =
            decode(server.get(&admin, &format!("/api/v2/goods/{}", sku.goods_id)));
        let category_id = if product.id == bound.id {
            Some(child_category.id)
        } else {
            None
        };
        let _: GoodsDto = server.write(
            &admin,
            Method::PUT,
            &format!("/api/v2/goods/{}", goods.id),
            &format!("{key}-category"),
            json!({
                "name": goods.name, "spec_base": goods.spec_base,
                "image_url": goods.image_url, "base_unit_id": goods.base_unit_id,
                "base_unit_name": goods.base_unit_name, "category_id": category_id,
                "reference_purchase_price": goods.reference_purchase_price,
                "reference_sale_price": goods.reference_sale_price,
                "flags": goods.flags, "active": goods.active
            }),
        );
    }

    let old_filter: Page<jxc_contracts::ProductDto> = decode(server.get(
        &admin,
        &format!(
            "/api/products?category_id={}&include_descendants=false&limit=20&offset=0",
            old_category.id
        ),
    ));
    assert_eq!(old_filter.total, 1, "只有未绑定商品仍按旧分类筛选");
    assert_eq!(old_filter.items[0].id, unbound.id);

    let child_filter: Page<jxc_contracts::ProductDto> = decode(server.get(
        &admin,
        &format!(
            "/api/products?category_id={}&include_descendants=false&limit=20&offset=0",
            child_category.id
        ),
    ));
    assert_eq!(child_filter.total, 1);
    assert_eq!(child_filter.items[0].id, bound.id);
    assert_eq!(child_filter.items[0].category_id, Some(child_category.id));

    let parent_filter: Page<jxc_contracts::ProductDto> = decode(server.get(
        &admin,
        &format!(
            "/api/products?category_id={}&include_descendants=true&limit=20&offset=0",
            goods_category.id
        ),
    ));
    assert_eq!(parent_filter.total, 1);
    assert_eq!(parent_filter.items[0].id, bound.id);

    let cleared_filter: Page<jxc_contracts::ProductDto> = decode(server.get(
        &admin,
        &format!(
            "/api/products?category_id={}&include_descendants=false&limit=20&offset=0",
            old_category.id
        ),
    ));
    assert!(
        cleared_filter
            .items
            .iter()
            .all(|item| item.id != cleared.id),
        "已绑定但 goods.category_id=NULL 时不得回退旧分类"
    );

    let delete_response = server.write_response(
        &admin,
        Method::DELETE,
        &format!("/api/product-categories/{}", child_category.id),
        "http-cat-delete-goods-reference",
        json!({}),
    );
    assert_eq!(
        delete_response.status(),
        StatusCode::BAD_REQUEST,
        "物料仍引用分类时应返回业务校验错误"
    );
}

#[test]
fn goods_reference_prices_save_to_new_model_and_require_admin() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let created = create_simple(
        &server,
        &admin,
        "HTTP-REF-PRICE",
        "http-ref-price-create-0001",
    );
    let request = json!({
        "name": created.goods.name,
        "spec_base": created.goods.spec_base,
        "base_unit_id": created.goods.base_unit_id,
        "base_unit_name": created.goods.base_unit_name,
        "category_id": created.goods.category_id,
        "reference_purchase_price": "12.340000",
        "reference_sale_price": "15.670000",
        "flags": created.goods.flags,
        "active": true
    });
    let updated: GoodsDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/v2/goods/{}", created.goods.id),
        "http-ref-price-update-0001",
        request.clone(),
    );
    assert_eq!(
        updated.reference_purchase_price.unwrap().to_string(),
        "12.340000"
    );
    assert_eq!(
        updated.reference_sale_price.unwrap().to_string(),
        "15.670000"
    );

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let pool = runtime
        .block_on(sqlx::SqlitePool::connect(
            server.process.database.to_str().unwrap(),
        ))
        .unwrap();
    runtime.block_on(async {
        let password_hash: String =
            sqlx::query_scalar("SELECT password_hash FROM users WHERE username='admin'")
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES (?1,?2,'ref-sales',?3,'参考价销售员','sales',1)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(login.user.tenant_id.to_string())
        .bind(password_hash)
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });
    let sales = server.client();
    server.login(&sales, "ref-sales");
    let response = server.write_response(
        &sales,
        Method::PUT,
        &format!("/api/v2/goods/{}", created.goods.id),
        "http-ref-price-sales-0001",
        request,
    );
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let audit: Page<MasterDataAuditLogDto> = decode(server.get(
        &admin,
        &format!(
            "/api/v2/master-data-audits?target_type=goods&target_id={}&limit=20&offset=0",
            created.goods.id
        ),
    ));
    let price_log = audit
        .items
        .iter()
        .find(|log| {
            log.changes
                .iter()
                .any(|change| change.field == "reference_purchase_price")
        })
        .unwrap();
    let change = price_log
        .changes
        .iter()
        .find(|change| change.field == "reference_purchase_price")
        .unwrap();
    assert_eq!(change.after, json!("12.340000"));
}

#[test]
fn master_data_audit_http_requires_admin_and_returns_field_diffs() {
    let server = TestServer::start();
    let admin = server.client();
    let login = server.login(&admin, "admin");
    let anonymous = server.client();
    assert_eq!(
        server
            .get(&anonymous, "/api/v2/master-data-audits")
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        server
            .get(&admin, "/api/v2/master-data-audits?target_type=invalid")
            .status(),
        StatusCode::BAD_REQUEST
    );

    let created = create_simple(&server, &admin, "HTTP-AUDIT-1", "http-audit-create-0001");
    let updated: GoodsDto = server.write(
        &admin,
        Method::PUT,
        &format!("/api/v2/goods/{}", created.goods.id),
        "http-audit-update-0001",
        json!({
            "name": "审计后的 HTTP 物料",
            "spec_base": "审计规格",
            "base_unit_name": "枚",
            "flags": { "purchase_allowed": true, "sales_allowed": true, "track_inventory": true },
            "active": true
        }),
    );
    assert_eq!(updated.name, "审计后的 HTTP 物料");

    let path = format!(
        "/api/v2/master-data-audits?target_type=goods&target_id={}&operator_user_id={}&limit=20&offset=0",
        created.goods.id, login.user.id
    );
    let page: Page<MasterDataAuditLogDto> = decode(server.get(&admin, &path));
    assert_eq!(page.total, 2, "create and update");
    assert_eq!(page.items.len(), 2);
    let log = page
        .items
        .iter()
        .find(|item| item.operate_type == "update")
        .unwrap();
    assert_eq!(log.operate_type, "update");
    assert_eq!(log.target_type, "goods");
    assert_eq!(log.target_code.as_deref(), Some("HTTP-AUDIT-1"));
    assert_eq!(log.target_name.as_deref(), Some("审计后的 HTTP 物料"));
    assert_eq!(log.operator_name.as_deref(), Some("系统管理员"));
    let name_change = log
        .changes
        .iter()
        .find(|change| change.field == "name")
        .unwrap();
    assert_eq!(name_change.before, json!("HTTP-AUDIT-1 物料"));
    assert_eq!(name_change.after, json!("审计后的 HTTP 物料"));

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let pool = runtime
        .block_on(sqlx::SqlitePool::connect(
            server.process.database.to_str().unwrap(),
        ))
        .unwrap();
    runtime.block_on(async {
        let password_hash: String =
            sqlx::query_scalar("SELECT password_hash FROM users WHERE username='admin'")
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES (?1,?2,'audit-sales',?3,'审计销售员','sales',1)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(login.user.tenant_id.to_string())
        .bind(password_hash)
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });
    let sales = server.client();
    server.login(&sales, "audit-sales");
    let forbidden = server.get(&sales, "/api/v2/master-data-audits");
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
}

#[test]
fn scan_merge_and_external_mapping_http_workflow() {
    let server = TestServer::start();
    let admin = server.client();
    server.login(&admin, "admin");

    let source = create_simple(&server, &admin, "HTTP-MERGE-SRC", "http-merge-src-0001");
    let target = create_simple(&server, &admin, "HTTP-MERGE-DST", "http-merge-dst-0001");
    let scan: jxc_contracts::SkuScanResultDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/skus/scan",
        "http-scan-is-read-only-0001",
        json!({ "code": source.sku.sku_code }),
    );
    assert_eq!(scan.status, "resolved");
    assert_eq!(scan.candidates[0].sku.id, source.sku.id);
    assert_eq!(scan.candidates[0].goods.id, source.goods.id);

    let binding: jxc_contracts::ExternalMappingDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/external-mappings",
        "http-mapping-bind-merge-0001",
        json!({
            "entity_type": "goods",
            "source_system": "shopify",
            "source_code": "HTTP-SRC-EXT-1",
            "target_id": source.goods.id
        }),
    );
    assert_eq!(binding.match_type, "manual");
    assert_eq!(binding.confidence, "1.0000");
    let page: Page<jxc_contracts::ExternalMappingDto> = decode(server.get(
        &admin,
        &format!(
            "/api/v2/external-mappings?entity_type=goods&source_system=shopify&target_id={}",
            source.goods.id
        ),
    ));
    assert_eq!(page.total, 1);
    let unbound = server.write_response(
        &admin,
        Method::DELETE,
        &format!("/api/v2/external-mappings/{}", binding.id),
        "http-mapping-unbind-before-merge-0001",
        json!({}),
    );
    assert!(unbound.status().is_success());

    let impact: jxc_contracts::GoodsMergeImpactDto = decode(server.get(
        &admin,
        &format!(
            "/api/v2/goods/{}/merge-impact?target_id={}",
            source.goods.id, target.goods.id
        ),
    ));
    assert!(impact.allowed, "{:?}", impact.blockers);
    assert_eq!(impact.source_sku_count, 1);
    let merged: jxc_contracts::GoodsMergeResultDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/goods/{}/merge", source.goods.id),
        "http-goods-merge-0001",
        json!({ "target_goods_id": target.goods.id }),
    );
    assert_eq!(merged.moved_sku_count, 1);
    assert!(!merged.source.active);
    let sku: SkuDto = decode(server.get(&admin, &format!("/api/v2/skus/{}", source.sku.id)));
    assert_eq!(sku.goods_id, target.goods.id);

    let replay: jxc_contracts::GoodsMergeResultDto = server.write(
        &admin,
        Method::POST,
        &format!("/api/v2/goods/{}/merge", source.goods.id),
        "http-goods-merge-0001",
        json!({ "target_goods_id": target.goods.id }),
    );
    assert_eq!(replay.moved_sku_count, 1);
    let anonymous = server.client();
    assert_eq!(
        server
            .write_response(
                &anonymous,
                Method::POST,
                "/api/v2/skus/scan",
                "http-scan-anonymous-0001",
                json!({ "code": "ANY" }),
            )
            .status(),
        StatusCode::UNAUTHORIZED
    );
}

#[test]
fn import_batch_http_wizard_matches_confirms_verifies_and_rolls_back() {
    let server = TestServer::start();
    let admin = server.client();
    let _login = server.login(&admin, "admin");

    let sku_a: GoodsWithDefaultSkuDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/goods/with-default-sku",
        "http-import-wizard-goods-a-0001",
        json!({
            "goods_code": "IMP-WIZ-A",
            "name": "导入测试商品甲",
            "spec_base": "30枚/盒",
            "base_unit_name": "枚",
            "sku_code": "IMP-WIZ-A-SKU",
            "conversion_rate": "1"
        }),
    );
    let sku_b: GoodsWithDefaultSkuDto = server.write(
        &admin,
        Method::POST,
        "/api/v2/goods/with-default-sku",
        "http-import-wizard-goods-b-0001",
        json!({
            "goods_code": "IMP-WIZ-B",
            "name": "导入测试商品乙",
            "spec_base": "30枚/盒",
            "base_unit_name": "枚",
            "sku_code": "IMP-WIZ-B-SKU",
            "conversion_rate": "1"
        }),
    );

    let batch: jxc_contracts::ImportBatchDto = server.write(
        &admin,
        Method::POST,
        "/api/import-batches",
        "http-import-wizard-create-0001",
        json!({ "source_system": "erp", "scope": "master_data" }),
    );
    assert_eq!(batch.status, "pending");
    let path = format!("/api/import-batches/{}", batch.id);

    let appended: jxc_contracts::ImportBatchDto = server.write(
        &admin,
        Method::POST,
        &format!("{path}/rows"),
        "http-import-wizard-append-0001",
        json!({
            "rows": [
                {
                    "source_doc_no": "IMP-WIZ-1",
                    "source_code": "EXT-AUTO-1",
                    "name": sku_a.goods.name,
                    "spec": sku_a.sku.sku_code,
                    "unit": sku_a.sku.unit_name,
                    "quantity": 2,
                    "unit_price": 3,
                    "amount": 6
                },
                {
                    "source_doc_no": "IMP-WIZ-2",
                    "source_code": "EXT-CONFLICT-1",
                    "name": "导入测试商品",
                    "spec": "IMP-WIZ",
                    "unit": "枚",
                    "quantity": 1,
                    "unit_price": 2,
                    "amount": 2
                }
            ]
        }),
    );
    assert_eq!(appended.total_rows, 2);

    let matched: jxc_contracts::ImportBatchDto = server.write(
        &admin,
        Method::POST,
        &format!("{path}/match"),
        "http-import-wizard-match-0001",
        json!({}),
    );
    assert_eq!(matched.status, "verifying");
    assert_eq!(matched.matched_rows, 1, "名称、规格、单位一致应自动绑定");
    assert_eq!(matched.conflict_rows, 1, "近似候选应进入人工队列");

    let rows: Vec<jxc_contracts::ImportStagingRowDto> =
        decode(server.get(&admin, &format!("{path}/rows")));
    assert_eq!(rows.len(), 2);
    let auto = rows
        .iter()
        .find(|row| row.row_no == 1)
        .expect("自动匹配行应存在");
    assert_eq!(auto.row_status, "matched");
    assert_eq!(
        auto.target_sku_id.as_deref(),
        Some(sku_a.sku.id.to_string().as_str())
    );
    let conflict = rows
        .iter()
        .find(|row| row.row_no == 2)
        .expect("冲突行应存在");
    assert_eq!(conflict.row_status, "conflict");

    let conflicts: Vec<jxc_contracts::ImportConflictDto> =
        decode(server.get(&admin, &format!("{path}/conflicts")));
    assert_eq!(conflicts.len(), 1);
    assert!(
        conflicts[0].candidates.len() >= 2,
        "冲突应展示可比候选：{:?}",
        conflicts[0].candidates
    );

    let confirmed: jxc_contracts::ImportStagingRowDto = server.write(
        &admin,
        Method::POST,
        &format!("{path}/rows/{}/confirm", conflict.id),
        "http-import-wizard-confirm-0001",
        json!({
            "entity_type": "sku",
            "target_id": sku_a.sku.id.to_string(),
            "reason": "HTTP 向导人工确认"
        }),
    );
    assert_eq!(confirmed.row_status, "matched");
    assert_eq!(
        confirmed.target_sku_id.as_deref(),
        Some(sku_a.sku.id.to_string().as_str())
    );

    let mapping: jxc_contracts::ExternalMappingDto = decode(server.get(
        &admin,
        &format!(
            "/api/v2/external-mappings/source?entity_type=sku&source_system=erp&source_code=EXT-CONFLICT-1"
        ),
    ));
    assert_eq!(mapping.target_id, sku_a.sku.id);
    assert_eq!(mapping.match_type, "manual");
    assert_eq!(mapping.batch_id, Some(batch.id.parse().unwrap()));

    let after_confirm: jxc_contracts::ImportBatchDto = decode(server.get(&admin, &path));
    assert_eq!(after_confirm.matched_rows, 2);
    assert_eq!(after_confirm.conflict_rows, 0);

    let report: jxc_contracts::ImportBatchReportDto = server.write(
        &admin,
        Method::POST,
        &format!("{path}/verify"),
        "http-import-wizard-verify-0001",
        json!({}),
    );
    assert_eq!(report.batch.status, "done");
    assert_eq!(report.total_rows, 2);
    assert_eq!(report.matched_rows, 2);
    assert_eq!(report.conflict_rows, 0);
    assert!(report.quantity_balanced);
    assert!(report.amount_balanced);
    assert!(report.document_count_balanced);

    let saved_report: jxc_contracts::ImportBatchReportDto =
        decode(server.get(&admin, &format!("{path}/report")));
    assert_eq!(saved_report.batch.status, "done");
    assert_eq!(saved_report.sku_coverage, "1");

    let posted_rollback = server.write_response(
        &admin,
        Method::POST,
        &format!("{path}/rollback"),
        "http-import-wizard-posted-rollback-0001",
        json!({ "reason": "已记账批次尝试整批回滚" }),
    );
    assert_eq!(posted_rollback.status(), StatusCode::CONFLICT);

    let rollback_batch: jxc_contracts::ImportBatchDto = server.write(
        &admin,
        Method::POST,
        "/api/import-batches",
        "http-import-wizard-create-0002",
        json!({ "source_system": "erp", "scope": "master_data" }),
    );
    let rollback_path = format!("/api/import-batches/{}", rollback_batch.id);
    let first: jxc_contracts::ImportBatchDto = server.write(
        &admin,
        Method::POST,
        &format!("{rollback_path}/rows"),
        "http-import-wizard-append-0002",
        json!({
            "rows": [{
                "source_doc_no": "IMP-WIZ-DUP",
                "source_code": "EXT-AUTO-1",
                "name": sku_a.goods.name,
                "spec": sku_a.sku.sku_code,
                "unit": sku_a.sku.unit_name,
                "quantity": 1,
                "unit_price": 1,
                "amount": 1
            }]
        }),
    );
    assert_eq!(first.total_rows, 1);
    let duplicate: jxc_contracts::ImportBatchDto = server.write(
        &admin,
        Method::POST,
        &format!("{rollback_path}/rows"),
        "http-import-wizard-append-0003",
        json!({
            "rows": [{
                "source_doc_no": "IMP-WIZ-DUP",
                "source_code": "EXT-CONFLICT-1",
                "name": sku_b.goods.name,
                "spec": sku_b.sku.sku_code,
                "unit": sku_b.sku.unit_name,
                "quantity": 1,
                "unit_price": 1,
                "amount": 1
            }]
        }),
    );
    assert_eq!(duplicate.total_rows, 2);
    let errors: Vec<jxc_contracts::ImportStagingRowDto> =
        decode(server.get(&admin, &format!("{rollback_path}/rows?status=error")));
    assert_eq!(errors.len(), 1, "重复来源单据号应标记为错误，不能覆盖");

    let rolled_back: jxc_contracts::ImportBatchDto = server.write(
        &admin,
        Method::POST,
        &format!("{rollback_path}/rollback"),
        "http-import-wizard-rollback-0001",
        json!({ "reason": "HTTP 向导未记账批次回滚" }),
    );
    assert_eq!(rolled_back.status, "rolled_back");
    let remaining: Vec<jxc_contracts::ImportStagingRowDto> =
        decode(server.get(&admin, &format!("{rollback_path}/rows")));
    assert!(remaining.is_empty());
}
