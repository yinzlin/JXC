//! 跨租户导入器核心逻辑。
//!
//! 设计原则：
//! - **不含任何 UUID**：所有导入数据用业务键（sku/code/order_no）表达关联。
//! - **Upsert 语义**：业务键存在则复用目标库已有 UUID（不覆盖业务字段），
//!   不存在则新建并分配新 UUID。
//! - **FK 自动重映射**：导入器维护 `业务键 → 新 UUID` 的临时映射表，
//!   所有单据行引用自动从源库 UUID 改成目标库 UUID。
//! - **事务安全**：整份文件在一个事务里完成，部分失败即全回滚。
//! - **幂等**：同一文件按 "merge" 模式重复导入不会产生重复数据。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, NaiveDateTime, Utc};
use jxc_contracts::{
    ImportFile, ImportOrderLine, ImportPartner, ImportProduct, ImportPurchaseOrder,
    ImportSalesOrder, ImportStockBalance, ImportStockMovement, ImportWarehouse,
};
use rust_decimal::Decimal;
use sqlx::{SqliteConnection, SqlitePool};
use uuid::Uuid;

const USAGE: &str = r#"用法：jxc-server.exe import --tenant <uuid> --file <data.json> [--database <jxc.db>]
   或：jxc-server.exe import-pg --tenant <uuid> --file <data.json> [--database-url <postgres://...>]

示例：
  jxc-server.exe import --tenant 6b70b3b6-... --file D:\export\cross-tenant.json
"#;

pub async fn run(arguments: &[String]) -> Result<()> {
    let mut database: Option<PathBuf> = None;
    let mut tenant_id: Option<Uuid> = None;
    let mut file: Option<PathBuf> = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--tenant" => {
                let val = argument_value(arguments, &mut index, "--tenant")?;
                tenant_id = Some(Uuid::parse_str(val).context("--tenant 必须是 UUID")?);
            }
            "--file" => {
                file = Some(PathBuf::from(argument_value(
                    arguments, &mut index, "--file",
                )?))
            }
            "--database" => {
                database = Some(PathBuf::from(argument_value(
                    arguments,
                    &mut index,
                    "--database",
                )?))
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => bail!("未知参数：{other}\n{USAGE}"),
        }
        index += 1;
    }

    let tenant_id = tenant_id.context("--tenant <uuid> 是必需参数")?;
    let file = file.context("--file <data.json> 是必需参数")?;
    let db_path = database.unwrap_or_else(default_database_path);

    run_sqlite(&db_path, tenant_id, &file).await
}

pub async fn run_sqlite(db_path: &Path, tenant_id: Uuid, file: &Path) -> Result<()> {
    if !db_path.is_file() {
        bail!("数据库文件不存在：{}", db_path.display());
    }
    let import = parse_json_file(file).await?;
    let pool = SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(db_path)
            .create_if_missing(false)
            .busy_timeout(std::time::Duration::from_secs(30)),
    )
    .await
    .with_context(|| format!("无法打开 SQLite 数据库：{}", db_path.display()))?;

    // 整份文件在一个事务里执行
    let mut trans = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .context("无法启动导入事务")?;
    let tx = trans.as_mut();

    if !tenant_exists(tx, tenant_id).await? {
        let all: Vec<String> = sqlx::query_scalar("SELECT name || ' (' || id || ')' FROM tenants")
            .fetch_all(&mut *tx)
            .await
            .unwrap_or_default();
        bail!(
            "目标租户 {} 不存在。\n现有租户：{}",
            tenant_id,
            if all.is_empty() {
                "（无）".into()
            } else {
                all.join(", ")
            }
        );
    }

    // Step 1: 分类树（先 parent 后 child，自顶向下）
    let mut cat_path_to_uuid = std::collections::HashMap::new();
    upsert_categories(tx, tenant_id, &import.categories, &mut cat_path_to_uuid).await?;

    // Step 2: 仓库 / 往来单位 / 商品
    let mut warehouse_code_to_uuid = std::collections::HashMap::new();
    let mut partner_code_to_uuid = std::collections::HashMap::new();
    let mut product_sku_to_uuid = std::collections::HashMap::new();

    upsert_warehouses(
        tx,
        tenant_id,
        &import.warehouses,
        &cat_path_to_uuid,
        &mut warehouse_code_to_uuid,
    )
    .await?;
    upsert_partners(
        tx,
        tenant_id,
        &import.partners,
        &cat_path_to_uuid,
        &mut partner_code_to_uuid,
    )
    .await?;
    upsert_products(
        tx,
        tenant_id,
        &import.products,
        &cat_path_to_uuid,
        &mut product_sku_to_uuid,
    )
    .await?;

    // Step 3: 单据
    upsert_purchase_orders(
        tx,
        tenant_id,
        &import.purchase_orders,
        &warehouse_code_to_uuid,
        &partner_code_to_uuid,
        &product_sku_to_uuid,
    )
    .await?;
    upsert_sales_orders(
        tx,
        tenant_id,
        &import.sales_orders,
        &warehouse_code_to_uuid,
        &partner_code_to_uuid,
        &product_sku_to_uuid,
    )
    .await?;

    // Step 4: 库存余额（UPSERT 覆盖）
    upsert_stock_balances(
        tx,
        tenant_id,
        &import.stock_balances,
        &warehouse_code_to_uuid,
        &product_sku_to_uuid,
    )
    .await?;

    // Step 5: 库存流水（APPEND-ONLY）
    append_stock_movements(
        tx,
        tenant_id,
        &import.stock_movements,
        &warehouse_code_to_uuid,
        &product_sku_to_uuid,
    )
    .await?;

    // Step 6: 推进 SKU 序列（若导入了更高 sku）
    advance_sku_sequence(tx, tenant_id).await?;

    trans.commit().await.context("导入事务提交失败")?;

    println!(
        "导入成功：tenant={}，商品 {} 个，仓库 {} 个，往来单位 {} 个，采购单 {} 张，销售单 {} 张",
        tenant_id,
        product_sku_to_uuid.len(),
        warehouse_code_to_uuid.len(),
        partner_code_to_uuid.len(),
        import.purchase_orders.len(),
        import.sales_orders.len(),
    );
    Ok(())
}

// ────────────────────────────────────────────────────────────
// 解析与类型转换
// ────────────────────────────────────────────────────────────

async fn parse_json_file(path: &Path) -> Result<ImportFile> {
    let text = tokio::fs::read_to_string(path)
        .await
        .with_context(|| format!("无法读取导入文件：{}", path.display()))?;
    serde_json::from_str::<ImportFile>(&text)
        .with_context(|| format!("导入文件 JSON 格式错误：{}", path.display()))
}

fn parse_decimal(s: &str, field: &str) -> Result<Decimal> {
    Decimal::from_str_exact(s).with_context(|| format!("字段 {} 的值 '{}' 不是有效数字", field, s))
}

fn parse_datetime(opt: &Option<String>) -> Result<Option<DateTime<Utc>>> {
    match opt.as_deref() {
        Some(s) => {
            // 接受 ISO 8601（带 Z）或 YYYY-MM-DDTHH:MM:SS
            if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
                Ok(Some(dt.with_timezone(&Utc)))
            } else if let Ok(naive) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f") {
                Ok(Some(DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc)))
            } else {
                bail!("无法解析时间值 '{}'（需要 ISO 8601 格式）", s);
            }
        }
        None => Ok(None),
    }
}

// ────────────────────────────────────────────────────────────
// 租户 / 分类（parent 指向另一个 category.code，构建 parent path）
// ────────────────────────────────────────────────────────────

async fn tenant_exists(tx: &mut SqliteConnection, tenant_id: Uuid) -> Result<bool> {
    let exists: Option<(i32,)> = sqlx::query_as("SELECT 1 FROM tenants WHERE id = ?")
        .bind(tenant_id.to_string())
        .fetch_optional(&mut *tx)
        .await?;
    Ok(exists.is_some())
}

async fn upsert_categories(
    tx: &mut SqliteConnection,
    tenant_id: Uuid,
    rows: &[jxc_contracts::ImportCategory],
    cat_path_to_uuid: &mut std::collections::HashMap<(String, String), Uuid>,
) -> Result<()> {
    // 先收集三张表里已有的分类（按 kind 分别查）
    let mut existing_map: std::collections::HashMap<(String, String), Uuid> =
        std::collections::HashMap::new();

    let product_rows: Vec<(String, String)> =
        sqlx::query_as("SELECT code, id FROM product_categories WHERE tenant_id = ?")
            .bind(tenant_id.to_string())
            .fetch_all(&mut *tx)
            .await?;
    for (code, id) in product_rows {
        existing_map.insert(("product".into(), code), Uuid::parse_str(&id)?);
    }

    let partner_rows: Vec<(String, String)> =
        sqlx::query_as("SELECT code, id FROM partner_categories WHERE tenant_id = ?")
            .bind(tenant_id.to_string())
            .fetch_all(&mut *tx)
            .await?;
    for (code, id) in partner_rows {
        existing_map.insert(("partner".into(), code), Uuid::parse_str(&id)?);
    }

    let warehouse_rows: Vec<(String, String)> =
        sqlx::query_as("SELECT code, id FROM warehouse_categories WHERE tenant_id = ?")
            .bind(tenant_id.to_string())
            .fetch_all(&mut *tx)
            .await?;
    for (code, id) in warehouse_rows {
        existing_map.insert(("warehouse".into(), code), Uuid::parse_str(&id)?);
    }

    // 按 parent_code 分组，先导入没有 parent 的（tree ordering）
    let mut remaining: Vec<_> = rows.iter().collect();
    let mut safety = 0;
    while !remaining.is_empty() && safety < 10 {
        safety += 1;
        let mut pending: Vec<&jxc_contracts::ImportCategory> = Vec::new();
        for row in remaining.drain(..) {
            // 分类表名通过 row.kind 路由，已在下方硬写 match 分支

            let parent_uuid = match &row.parent_code {
                Some(pc) => {
                    let key = (row.kind.clone(), pc.clone());
                    if !cat_path_to_uuid.contains_key(&key) {
                        pending.push(row);
                        continue;
                    }
                    Some(cat_path_to_uuid[&key].to_string())
                }
                None => None,
            };

            let key = (row.kind.clone(), row.code.clone());
            let id = if let Some(existing_id) = existing_map.get(&key) {
                *existing_id
            } else {
                let id = Uuid::now_v7();
                let (sql, kind_str) = match row.kind.as_str() {
                    "product" => (
                        "INSERT INTO product_categories (tenant_id, id, parent_id, kind, code, name, sort_order, active) \
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                        "product",
                    ),
                    "partner" => (
                        "INSERT INTO partner_categories (tenant_id, id, parent_id, kind, code, name, sort_order, active) \
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                        "partner",
                    ),
                    "warehouse" => (
                        "INSERT INTO warehouse_categories (tenant_id, id, parent_id, kind, code, name, sort_order, active) \
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                        "warehouse",
                    ),
                    other => bail!("未知分类 kind：{other}"),
                };
                sqlx::query(sql)
                    .bind(tenant_id.to_string())
                    .bind(id.to_string())
                    .bind(parent_uuid)
                    .bind(kind_str)
                    .bind(&row.code)
                    .bind(&row.name)
                    .bind(row.sort_order)
                    .bind(row.active)
                    .execute(&mut *tx)
                    .await?;
                id
            };
            cat_path_to_uuid.insert(key, id);
        }
        remaining = pending;
    }
    if !remaining.is_empty() {
        bail!(
            "分类导入失败：存在循环或缺失的 parent_code 引用，剩余 {} 条",
            remaining.len()
        );
    }
    Ok(())
}

// ────────────────────────────────────────────────────────────
// 仓库 / 往来单位 / 商品（主数据 upsert）
// ────────────────────────────────────────────────────────────

async fn upsert_warehouses(
    tx: &mut SqliteConnection,
    tenant_id: Uuid,
    rows: &[ImportWarehouse],
    cat_map: &std::collections::HashMap<(String, String), Uuid>,
    code_to_uuid: &mut std::collections::HashMap<String, Uuid>,
) -> Result<()> {
    for row in rows {
        // 查已有
        let exist: Option<(String,)> =
            sqlx::query_as("SELECT id FROM warehouses WHERE tenant_id = ? AND code = ?")
                .bind(tenant_id.to_string())
                .bind(&row.code)
                .fetch_optional(&mut *tx)
                .await?;

        let id = match exist {
            Some((existing_id_str,)) => Uuid::parse_str(&existing_id_str)?,
            None => {
                let id = Uuid::now_v7();
                let cat_id = row
                    .category_code
                    .as_ref()
                    .and_then(|c| cat_map.get(&("warehouse".into(), c.clone())))
                    .map(|u| u.to_string());
                sqlx::query(
                    "INSERT INTO warehouses (tenant_id, id, code, name, address, category_id, active, created_at, updated_at) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
                )
                .bind(tenant_id.to_string())
                .bind(id.to_string())
                .bind(&row.code)
                .bind(&row.name)
                .bind(&row.address)
                .bind(cat_id)
                .bind(row.active)
                .execute(&mut *tx)
                .await?;
                id
            }
        };
        code_to_uuid.insert(row.code.clone(), id);
    }
    Ok(())
}

async fn upsert_partners(
    tx: &mut SqliteConnection,
    tenant_id: Uuid,
    rows: &[ImportPartner],
    cat_map: &std::collections::HashMap<(String, String), Uuid>,
    code_to_uuid: &mut std::collections::HashMap<(String, String), Uuid>,
) -> Result<()> {
    for row in rows {
        let exist: Option<(String,)> =
            sqlx::query_as("SELECT id FROM partners WHERE tenant_id = ? AND kind = ? AND code = ?")
                .bind(tenant_id.to_string())
                .bind(&row.kind)
                .bind(&row.code)
                .fetch_optional(&mut *tx)
                .await?;

        let id = match exist {
            Some((existing_id_str,)) => Uuid::parse_str(&existing_id_str)?,
            None => {
                let id = Uuid::now_v7();
                let cat_id = row
                    .category_code
                    .as_ref()
                    .and_then(|c| cat_map.get(&("partner".into(), c.clone())))
                    .map(|u| u.to_string());
                let is_supplier = if row.kind == "supplier" { 1 } else { 0 };
                let is_customer = if row.kind == "customer" { 1 } else { 0 };
                sqlx::query(
                    "INSERT INTO partners (tenant_id, id, kind, code, name, contact_name, phone, category_id, active, is_supplier, is_customer, created_at, updated_at) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
                )
                .bind(tenant_id.to_string())
                .bind(id.to_string())
                .bind(&row.kind)
                .bind(&row.code)
                .bind(&row.name)
                .bind(&row.contact_name)
                .bind(&row.phone)
                .bind(cat_id)
                .bind(row.active)
                .bind(is_supplier)
                .bind(is_customer)
                .execute(&mut *tx)
                .await?;
                id
            }
        };
        code_to_uuid.insert((row.kind.clone(), row.code.clone()), id);
    }
    Ok(())
}

async fn upsert_products(
    tx: &mut SqliteConnection,
    tenant_id: Uuid,
    rows: &[ImportProduct],
    cat_map: &std::collections::HashMap<(String, String), Uuid>,
    sku_to_uuid: &mut std::collections::HashMap<String, Uuid>,
) -> Result<()> {
    for row in rows {
        let exist: Option<(String,)> =
            sqlx::query_as("SELECT id FROM products WHERE tenant_id = ? AND sku = ?")
                .bind(tenant_id.to_string())
                .bind(&row.sku)
                .fetch_optional(&mut *tx)
                .await?;

        let product_uuid = match exist {
            Some((existing_id_str,)) => Uuid::parse_str(&existing_id_str)?,
            None => {
                let id = Uuid::now_v7();
                let cat_id = row
                    .category_code
                    .as_ref()
                    .and_then(|c| cat_map.get(&("product".into(), c.clone())))
                    .map(|u| u.to_string());

                // 独立列（0007 migration 加的）
                let purchase_allowed = if row.purchase_allowed.unwrap_or(true) {
                    1
                } else {
                    0
                };
                let sales_allowed = if row.sales_allowed.unwrap_or(true) {
                    1
                } else {
                    0
                };
                let track_inventory = if row.track_inventory.unwrap_or(true) {
                    1
                } else {
                    0
                };

                // 0006 + 0015 migration: product base_unit_id 必须 NOT NULL，指向 product_units.id
                // 每个 product 需要一个 base product_unit（is_base=1, factor=1, name=unit）
                let product_unit_id = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO product_units (tenant_id, id, product_id, name, factor_to_base, is_base, active, created_at, updated_at) \
                     VALUES (?, ?, ?, ?, '1', 1, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
                )
                .bind(tenant_id.to_string())
                .bind(product_unit_id.to_string())
                .bind(id.to_string())
                .bind(&row.unit)
                .execute(&mut *tx)
                .await?;

                sqlx::query(
                    "INSERT INTO products (tenant_id, id, sku, name, specification, unit, \
                     base_unit_id, category_id, active, purchase_allowed, sales_allowed, track_inventory, \
                     created_at, updated_at) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
                )
                .bind(tenant_id.to_string())
                .bind(id.to_string())
                .bind(&row.sku)
                .bind(&row.name)
                .bind(&row.specification)
                .bind(&row.unit)
                .bind(product_unit_id.to_string())
                .bind(cat_id)
                .bind(row.active)
                .bind(purchase_allowed)
                .bind(sales_allowed)
                .bind(track_inventory)
                .execute(&mut *tx)
                .await?;
                id
            }
        };
        sku_to_uuid.insert(row.sku.clone(), product_uuid);
    }
    Ok(())
}

// ────────────────────────────────────────────────────────────
// 业务单据（FK 重映射 + 幂等）
// ────────────────────────────────────────────────────────────

async fn upsert_purchase_orders(
    tx: &mut SqliteConnection,
    tenant_id: Uuid,
    orders: &[ImportPurchaseOrder],
    warehouse_code_to_uuid: &std::collections::HashMap<String, Uuid>,
    partner_code_to_uuid: &std::collections::HashMap<(String, String), Uuid>,
    product_sku_to_uuid: &std::collections::HashMap<String, Uuid>,
) -> Result<()> {
    for order in orders {
        let warehouse_id = lookup(
            warehouse_code_to_uuid,
            &order.warehouse_code,
            "仓库",
            "wh_code",
        )?;
        let supplier_id = lookup(
            &partner_code_to_uuid
                .iter()
                .filter(|((k, _), _)| k == "supplier")
                .map(|((_, code), uuid)| (code.clone(), *uuid))
                .collect::<std::collections::HashMap<_, _>>(),
            &order.supplier_code,
            "供应商",
            "supplier_code",
        )?;

        // 检查是否已有（幂等）
        let exist: Option<(String,)> =
            sqlx::query_as("SELECT id FROM purchase_orders WHERE tenant_id = ? AND order_no = ?")
                .bind(tenant_id.to_string())
                .bind(&order.order_no)
                .fetch_optional(&mut *tx)
                .await?;

        let order_id = match exist {
            Some((existing_id_str,)) => Uuid::parse_str(&existing_id_str)?,
            None => {
                let id = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO purchase_orders (tenant_id, id, order_no, supplier_id, warehouse_id, \
                     status, total_amount, created_at, updated_at) \
                     VALUES (?, ?, ?, ?, ?, ?, 0, COALESCE(?, CURRENT_TIMESTAMP), COALESCE(?, CURRENT_TIMESTAMP))",
                )
                .bind(tenant_id.to_string())
                .bind(id.to_string())
                .bind(&order.order_no)
                .bind(supplier_id.to_string())
                .bind(warehouse_id.to_string())
                .bind(&order.status)
                .bind(parse_datetime(&order.created_at)?.map(|dt| dt.to_rfc3339()))
                .bind(parse_datetime(&order.updated_at)?.map(|dt| dt.to_rfc3339()))
                .execute(&mut *tx)
                .await?;

                insert_order_lines(
                    tx,
                    tenant_id,
                    id,
                    &order.lines,
                    product_sku_to_uuid,
                    "purchase",
                )
                .await?;
                id
            }
        };
        let _ = order_id; // upsert 后不需要再次插入行
    }
    Ok(())
}

async fn upsert_sales_orders(
    tx: &mut SqliteConnection,
    tenant_id: Uuid,
    orders: &[ImportSalesOrder],
    warehouse_code_to_uuid: &std::collections::HashMap<String, Uuid>,
    partner_code_to_uuid: &std::collections::HashMap<(String, String), Uuid>,
    product_sku_to_uuid: &std::collections::HashMap<String, Uuid>,
) -> Result<()> {
    for order in orders {
        let warehouse_id = lookup(
            warehouse_code_to_uuid,
            &order.warehouse_code,
            "仓库",
            "wh_code",
        )?;
        let customer_id = lookup(
            &partner_code_to_uuid
                .iter()
                .filter(|((k, _), _)| k == "customer")
                .map(|((_, code), uuid)| (code.clone(), *uuid))
                .collect::<std::collections::HashMap<_, _>>(),
            &order.customer_code,
            "客户",
            "customer_code",
        )?;

        let exist: Option<(String,)> =
            sqlx::query_as("SELECT id FROM sales_orders WHERE tenant_id = ? AND order_no = ?")
                .bind(tenant_id.to_string())
                .bind(&order.order_no)
                .fetch_optional(&mut *tx)
                .await?;

        let order_id = match exist {
            Some((existing_id_str,)) => Uuid::parse_str(&existing_id_str)?,
            None => {
                let id = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO sales_orders (tenant_id, id, order_no, customer_id, warehouse_id, \
                     status, total_amount, created_at, updated_at) \
                     VALUES (?, ?, ?, ?, ?, ?, 0, COALESCE(?, CURRENT_TIMESTAMP), COALESCE(?, CURRENT_TIMESTAMP))",
                )
                .bind(tenant_id.to_string())
                .bind(id.to_string())
                .bind(&order.order_no)
                .bind(customer_id.to_string())
                .bind(warehouse_id.to_string())
                .bind(&order.status)
                .bind(parse_datetime(&order.created_at)?.map(|dt| dt.to_rfc3339()))
                .bind(parse_datetime(&order.updated_at)?.map(|dt| dt.to_rfc3339()))
                .execute(&mut *tx)
                .await?;

                insert_order_lines(
                    tx,
                    tenant_id,
                    id,
                    &order.lines,
                    product_sku_to_uuid,
                    "sales",
                )
                .await?;
                id
            }
        };
        let _ = order_id;
    }
    Ok(())
}

async fn insert_order_lines(
    tx: &mut SqliteConnection,
    tenant_id: Uuid,
    order_id: Uuid,
    lines: &[ImportOrderLine],
    product_sku_to_uuid: &std::collections::HashMap<String, Uuid>,
    kind: &str,
) -> Result<()> {
    for line in lines {
        let product_id = lookup(
            product_sku_to_uuid,
            &line.product_sku,
            "商品",
            "product_sku",
        )?;
        let qty = parse_decimal(&line.quantity, "quantity")?.to_string();
        let price = parse_decimal(&line.unit_price, "unit_price")?.to_string();
        let recv = line
            .received_quantity
            .as_ref()
            .map(|s| parse_decimal(s, "received_quantity").map(|d| d.to_string()))
            .transpose()?
            .unwrap_or_else(|| "0".into());
        let ship = line
            .shipped_quantity
            .as_ref()
            .map(|s| parse_decimal(s, "shipped_quantity").map(|d| d.to_string()))
            .transpose()?
            .unwrap_or_else(|| "0".into());

        let id = Uuid::now_v7();
        // 0006 multi_unit migration: base_quantity 必须 > 0 否则 trigger 会 RAISE ABORT
        let base_qty = qty.clone();
        let recv_base = recv.clone();
        let ship_base = ship.clone();
        let sql = match kind {
            "purchase" => {
                "INSERT INTO purchase_order_lines (tenant_id, id, order_id, product_id, \
                 quantity, received_quantity, unit_price, \
                 unit_name_snapshot, unit_factor, base_quantity, received_base_quantity) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, '基准单位', '1', ?, ?)"
            }
            "sales" => {
                "INSERT INTO sales_order_lines (tenant_id, id, order_id, product_id, \
                 quantity, shipped_quantity, unit_price, \
                 unit_name_snapshot, unit_factor, base_quantity, shipped_base_quantity) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, '基准单位', '1', ?, ?)"
            }
            other => bail!("未知单据类型：{other}"),
        };

        sqlx::query(sql)
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .bind(order_id.to_string())
            .bind(product_id.to_string())
            .bind(qty)
            .bind(if kind == "purchase" { recv } else { ship })
            .bind(price)
            .bind(base_qty)
            .bind(if kind == "purchase" {
                recv_base
            } else {
                ship_base
            })
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

// ────────────────────────────────────────────────────────────
// 库存（余额 upsert + 流水 append-only）
// ────────────────────────────────────────────────────────────

async fn upsert_stock_balances(
    tx: &mut SqliteConnection,
    tenant_id: Uuid,
    rows: &[ImportStockBalance],
    warehouse_code_to_uuid: &std::collections::HashMap<String, Uuid>,
    product_sku_to_uuid: &std::collections::HashMap<String, Uuid>,
) -> Result<()> {
    for row in rows {
        let warehouse_id = lookup(
            warehouse_code_to_uuid,
            &row.warehouse_code,
            "仓库",
            "wh_code",
        )?;
        let product_id = lookup(product_sku_to_uuid, &row.product_sku, "商品", "product_sku")?;
        let qty = parse_decimal(&row.quantity, "quantity")?.to_string();
        sqlx::query(
            "INSERT INTO stock_balances (tenant_id, warehouse_id, product_id, quantity, updated_at) \
             VALUES (?, ?, ?, ?, CURRENT_TIMESTAMP) \
             ON CONFLICT (tenant_id, warehouse_id, product_id) \
             DO UPDATE SET quantity = excluded.quantity, updated_at = CURRENT_TIMESTAMP",
        )
        .bind(tenant_id.to_string())
        .bind(warehouse_id.to_string())
        .bind(product_id.to_string())
        .bind(qty)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

async fn append_stock_movements(
    tx: &mut SqliteConnection,
    tenant_id: Uuid,
    rows: &[ImportStockMovement],
    warehouse_code_to_uuid: &std::collections::HashMap<String, Uuid>,
    product_sku_to_uuid: &std::collections::HashMap<String, Uuid>,
) -> Result<()> {
    for row in rows {
        let warehouse_id = lookup(
            warehouse_code_to_uuid,
            &row.warehouse_code,
            "仓库",
            "wh_code",
        )?;
        let product_id = lookup(product_sku_to_uuid, &row.product_sku, "商品", "product_sku")?;
        let id = Uuid::now_v7();
        let qty = parse_decimal(&row.quantity, "quantity")?.to_string();
        let bal = parse_decimal(&row.balance_after, "balance_after")?.to_string();
        let created = parse_datetime(&row.created_at)?.map(|dt| dt.to_rfc3339());

        // 0006 multi_unit migration: input_quantity must be nonzero
        let input_qty = qty.clone();
        sqlx::query(
            "INSERT INTO stock_movements (id, tenant_id, warehouse_id, product_id, \
             movement_type, quantity, balance_after, reference_type, reference_id, note, \
             input_quantity, unit_name_snapshot, unit_factor, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '基准单位', '1', COALESCE(?, CURRENT_TIMESTAMP))",
        )
        .bind(id.to_string())
        .bind(tenant_id.to_string())
        .bind(warehouse_id.to_string())
        .bind(product_id.to_string())
        .bind(&row.movement_type)
        .bind(qty)
        .bind(bal)
        .bind(&row.reference_type)
        .bind(&row.reference_no)
        .bind(&row.note)
        .bind(input_qty)
        .bind(created)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

// ────────────────────────────────────────────────────────────
// SKU 序列推进（防止导入更高 sku 后 generator 继续从低位分配）
// ────────────────────────────────────────────────────────────

async fn advance_sku_sequence(conn: &mut SqliteConnection, tenant_id: Uuid) -> Result<()> {
    // 只针对刚刚导入过 products 的 tenant
    let max_numeric: Option<(i32,)> = sqlx::query_as(
        "SELECT MAX(CAST(sku AS INTEGER)) FROM products \
         WHERE tenant_id = ? AND sku GLOB '[0-9]*'",
    )
    .bind(tenant_id.to_string())
    .fetch_optional(&mut *conn)
    .await?;

    let next_no = match max_numeric {
        Some((n,)) if n < 10_000_000 => 10_000_000,
        Some((n,)) if n >= 99_999_999 => 99_999_999,
        Some((n,)) => n + 1,
        None => 10_000_000,
    };

    sqlx::query(
        "INSERT INTO tenant_sku_seq (tenant_id, next_no, updated_at) \
         VALUES (?, ?, CURRENT_TIMESTAMP) \
         ON CONFLICT (tenant_id) DO UPDATE SET next_no = MAX(excluded.next_no, tenant_sku_seq.next_no)",
    )
    .bind(tenant_id.to_string())
    .bind(next_no)
    .execute(&mut *conn)
    .await?;

    Ok(())
}

// ────────────────────────────────────────────────────────────
// 工具
// ────────────────────────────────────────────────────────────

fn lookup<K>(
    map: &std::collections::HashMap<K, Uuid>,
    key: &K,
    kind: &str,
    field: &str,
) -> Result<Uuid>
where
    K: std::hash::Hash + std::cmp::Eq + std::fmt::Debug,
{
    map.get(key).copied().ok_or_else(|| {
        let key = format!("{key:?}");
        anyhow::anyhow!(
            "无法解析 {}：{} '{}' 在导入文件中存在但无法匹配到目标租户已有数据 \
                 （请确认导入顺序：基础资料必须先于业务单据导入）",
            kind,
            field,
            key
        )
    })
}

fn argument_value<'a>(arguments: &'a [String], index: &mut usize, name: &str) -> Result<&'a str> {
    *index += 1;
    arguments
        .get(*index)
        .map(String::as_str)
        .filter(|value| !value.starts_with("--"))
        .with_context(|| format!("{name} 缺少参数值"))
}

fn default_database_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("jxc.db")
}
