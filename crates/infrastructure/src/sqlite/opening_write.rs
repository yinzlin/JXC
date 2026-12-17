use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use rust_decimal::Decimal;
use sqlx::{QueryBuilder, Sqlite, SqliteConnection, SqlitePool};
use uuid::Uuid;

use jxc_application::{AppError, OpeningWritePort};
use jxc_domain::{
    MovementType, OpeningInitialization, PartnerRole, ProductId, StockMovement, StockQuantity,
    TenantId, UnitSnapshot,
};

use crate::{
    error::InfraError,
    sqlite::{
        opening::load_latest,
        support::{boolean, decimal, text, timestamp, uuid},
        write::{begin_immediate, reserve_idempotency},
    },
};

pub struct SqliteOpeningWriter {
    pool: SqlitePool,
}

impl SqliteOpeningWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl OpeningWritePort for SqliteOpeningWriter {
    async fn initialize(
        &self,
        initialization: &OpeningInitialization,
        idempotency_key: &str,
    ) -> Result<OpeningInitialization, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            initialization.tenant_id,
            idempotency_key,
            "opening_initialization.create",
            "opening_initialization",
            &initialization.tenant_id.to_string(),
        )
        .await?;
        if !inserted {
            let existing = load_latest(&mut tx, initialization.tenant_id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键对应的期初初始化不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }

        if load_latest(&mut tx, initialization.tenant_id)
            .await?
            .is_some()
        {
            return Err(AppError::conflict("本租户已完成上线期初初始化"));
        }
        ensure_no_business_data(&mut tx, initialization.tenant_id).await?;
        let units = validate_references(&mut tx, initialization).await?;
        let product_to_sku = load_product_sku_bindings(&mut tx, initialization).await?;

        sqlx::query(
            "INSERT INTO opening_initializations (id, tenant_id, initialization_date, note, created_by, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
        )
        .bind(initialization.id.to_string())
        .bind(initialization.tenant_id.to_string())
        .bind(initialization.initialization_date.to_string())
        .bind(&initialization.note)
        .bind(initialization.created_by.to_string())
        .bind(timestamp(initialization.created_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        // Tracked for future audit cross-checking; intentionally unused right now.
        for line in &initialization.stock_lines {
            let bound_sku = product_to_sku
                .get(&line.product_id.as_uuid())
                .ok_or_else(|| {
                    AppError::validation(format!(
                        "期初商品 {} 尚未绑定 SKU，请先执行商品关联绑定",
                        line.product_id
                    ))
                })?;
            if line
                .sku_id
                .is_some_and(|requested| requested.as_uuid() != *bound_sku)
            {
                return Err(AppError::validation("期初行指定的 SKU 与商品绑定不一致"));
            }
            let sku_id = bound_sku.to_string();
            let batch_no = line.batch_no.as_str();
            let expire_date = line.expire_date.map(|date| date.to_string());

            let total_cost = line.total_cost()?;

            // Persist opening line with resolved sku_id and integer fixed-point copies
            let qty_int = decimal_to_qty_int(line.quantity)?;
            let cost_int = decimal_to_cost_int(line.unit_cost)?;
            sqlx::query(
                "INSERT INTO opening_stock_lines (id, tenant_id, initialization_id, warehouse_id, product_id, quantity, unit_cost, total_cost, sku_id, sku_qty, sku_unit_cost, note, batch_no, expire_date) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            )
            .bind(line.id.to_string())
            .bind(initialization.tenant_id.to_string())
            .bind(initialization.id.to_string())
            .bind(line.warehouse_id.to_string())
            .bind(line.product_id.to_string())
            .bind(line.quantity.to_string())
            .bind(line.unit_cost.to_string())
            .bind(total_cost.to_string())
            .bind(&sku_id)
            .bind(qty_int)
            .bind(cost_int)
            .bind(&line.note)
            .bind(batch_no)
            .bind(expire_date.as_deref())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;

            // Legacy v1 stock_movements stay per line; stock_balances is
            // aggregated below because v1 balances have no batch dimension.
            let unit = units
                .get(&line.product_id)
                .ok_or_else(|| AppError::validation("期初商品基准单位不存在"))?;
            let stock_quantity = StockQuantity::new(line.quantity, unit.clone())?;
            let mut movement = StockMovement::new_with_stock_quantity(
                initialization.tenant_id,
                line.warehouse_id,
                line.product_id,
                MovementType::AdjustmentIn,
                stock_quantity,
                line.quantity,
                "opening_initialization".to_string(),
                initialization.id.to_string(),
                line.note.clone(),
            )?;
            movement.created_at = initialization.created_at;
            insert_movement(&mut tx, &movement).await?;

            // v2 ledger: stocks + stock_flows + stock_cost_flows
            let now_str = timestamp(initialization.created_at);
            // Compute amount as Decimal quantity * unit_cost, then convert to 4dp INTEGER.
            let amount_dec = line.quantity * line.unit_cost;
            let amount_4dp = decimal_to_qty_int(amount_dec)?; // 4dp scaling matches stocks.total_amount

            // Insert stocks (fresh table; ensure_no_business_data guarantees clean state)
            let stock_id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO stocks (id, tenant_id, warehouse_id, sku_id, batch_no, expire_date, qty, reserved_qty, avg_cost, total_amount, version, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,0,?8,?9,0,?10,?10)",
            )
            .bind(stock_id.to_string())
            .bind(initialization.tenant_id.to_string())
            .bind(line.warehouse_id.to_string())
            .bind(&sku_id)
            .bind(batch_no)
            .bind(expire_date.as_deref())
            .bind(qty_int)
            .bind(cost_int)
            .bind(amount_4dp)
            .bind(&now_str)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;

            // stock_flow (qty_after = qty since this is the first balance row)
            let flow_id = Uuid::now_v7();
            let source_line_key = format!("opening:{}.{}", initialization.id, line.id);
            sqlx::query(
                "INSERT INTO stock_flows (id, tenant_id, warehouse_id, sku_id, batch_no, direction, movement_type, qty, qty_after, input_qty, reference_type, reference_id, source_line_key, request_key, occurred_at, created_at) VALUES (?1,?2,?3,?4,?5,'in','opening_initialization',?6,?6,?7,'opening_initialization',?8,?9,?10,?11,?11)",
            )
            .bind(flow_id.to_string())
            .bind(initialization.tenant_id.to_string())
            .bind(line.warehouse_id.to_string())
            .bind(&sku_id)
            .bind(batch_no)
            .bind(qty_int)
            .bind(None::<i64>)
            .bind(initialization.id.to_string())
            .bind(&source_line_key)
            .bind(format!("opening-{}", initialization.id))
            .bind(&now_str)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;

            // stock_cost_flow
            let cost_flow_id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO stock_cost_flows (id, tenant_id, warehouse_id, sku_id, batch_no, bill_id, bill_detail_id, direction, qty, unit_cost, amount, method, cost_layer_id, is_estimated, reversed, reversal_of, occurred_at, created_at) VALUES (?1,?2,?3,?4,?5,NULL,NULL,'in',?6,?7,?8,'moving_avg',NULL,0,0,NULL,?9,?9)",
            )
            .bind(cost_flow_id.to_string())
            .bind(initialization.tenant_id.to_string())
            .bind(line.warehouse_id.to_string())
            .bind(&sku_id)
            .bind(batch_no)
            .bind(qty_int)
            .bind(cost_int)
            .bind(amount_4dp)
            .bind(&now_str)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }

        // v1 balances cannot represent batches, so sum all batches of the same
        // warehouse/product into one legacy balance row.
        let mut legacy_balances: HashMap<(String, String), Decimal> = HashMap::new();
        for line in &initialization.stock_lines {
            let key = (line.warehouse_id.to_string(), line.product_id.to_string());
            *legacy_balances.entry(key).or_insert(Decimal::ZERO) += line.quantity;
        }
        for ((warehouse_id, product_id), quantity) in legacy_balances {
            let result = sqlx::query(
                "INSERT INTO stock_balances (tenant_id, warehouse_id, product_id, quantity, updated_at) VALUES (?1,?2,?3,?4,?5) ON CONFLICT DO NOTHING",
            )
            .bind(initialization.tenant_id.to_string())
            .bind(warehouse_id)
            .bind(product_id)
            .bind(quantity.to_string())
            .bind(timestamp(initialization.created_at))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            if result.rows_affected() == 0 {
                return Err(AppError::conflict("库存余额已存在，不能执行上线期初初始化"));
            }
        }

        for line in &initialization.balance_lines {
            sqlx::query(
                "INSERT INTO opening_balance_lines (id, tenant_id, initialization_id, partner_id, balance_kind, amount, note) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            )
            .bind(line.id.to_string())
            .bind(initialization.tenant_id.to_string())
            .bind(initialization.id.to_string())
            .bind(line.partner_id.to_string())
            .bind(line.kind.as_str())
            .bind(line.amount.to_string())
            .bind(&line.note)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }

        tx.commit().await.map_err(InfraError::from)?;
        Ok(initialization.clone())
    }
}

async fn ensure_no_business_data(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
) -> Result<(), AppError> {
    let exists: i64 = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM stock_movements WHERE tenant_id=?1)
         OR EXISTS(SELECT 1 FROM stock_balances WHERE tenant_id=?1)
         OR EXISTS(SELECT 1 FROM purchase_orders WHERE tenant_id=?1)
         OR EXISTS(SELECT 1 FROM sales_orders WHERE tenant_id=?1)
         OR EXISTS(SELECT 1 FROM stocks WHERE tenant_id=?1)
         OR EXISTS(SELECT 1 FROM stock_flows WHERE tenant_id=?1)
         OR EXISTS(SELECT 1 FROM stock_cost_flows WHERE tenant_id=?1)",
    )
    .bind(tenant_id.to_string())
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if exists != 0 {
        return Err(AppError::conflict(
            "已有库存流水、库存余额、业务单据或 v2 账本数据，不能执行上线期初初始化",
        ));
    }
    Ok(())
}

async fn validate_references(
    tx: &mut SqliteConnection,
    initialization: &OpeningInitialization,
) -> Result<HashMap<ProductId, UnitSnapshot>, AppError> {
    let tenant = initialization.tenant_id;
    let product_ids: HashSet<Uuid> = initialization
        .stock_lines
        .iter()
        .map(|line| line.product_id.as_uuid())
        .collect();
    let warehouse_ids: HashSet<Uuid> = initialization
        .stock_lines
        .iter()
        .map(|line| line.warehouse_id.as_uuid())
        .collect();
    let partner_ids: HashSet<Uuid> = initialization
        .balance_lines
        .iter()
        .map(|line| line.partner_id.as_uuid())
        .collect();

    if !product_ids.is_empty() {
        let mut query = QueryBuilder::new("SELECT id FROM products WHERE tenant_id = ");
        query.push_bind(tenant.to_string());
        push_uuid_filter(&mut query, &product_ids);
        query.push(" AND active = 1 AND track_inventory = 1");
        let values = query
            .build_query_scalar::<String>()
            .fetch_all(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        let valid = parse_uuid_set(values)?;
        if valid != product_ids {
            return Err(AppError::conflict("期初商品不存在、已停用或未启用库存管理"));
        }
    }

    if !warehouse_ids.is_empty() {
        let mut query = QueryBuilder::new("SELECT id FROM warehouses WHERE tenant_id = ");
        query.push_bind(tenant.to_string());
        push_uuid_filter(&mut query, &warehouse_ids);
        query.push(" AND active = 1");
        let values = query
            .build_query_scalar::<String>()
            .fetch_all(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        let valid = parse_uuid_set(values)?;
        if valid != warehouse_ids {
            return Err(AppError::conflict("期初仓库不存在或已停用"));
        }
    }

    if !partner_ids.is_empty() {
        let mut query = QueryBuilder::new(
            "SELECT id, is_supplier, is_customer, active FROM partners WHERE tenant_id = ",
        );
        query.push_bind(tenant.to_string());
        push_uuid_filter(&mut query, &partner_ids);
        let rows = query
            .build()
            .fetch_all(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        let mut partners = HashMap::new();
        for row in rows {
            partners.insert(
                uuid_value(&text(&row, "id")?)?,
                (
                    boolean(&row, "is_supplier")?,
                    boolean(&row, "is_customer")?,
                    boolean(&row, "active")?,
                ),
            );
        }
        if partners.len() != partner_ids.len() {
            return Err(AppError::conflict("期初往来单位不存在或不属于当前租户"));
        }
        for line in &initialization.balance_lines {
            let (is_supplier, is_customer, active) = partners
                .get(&line.partner_id.as_uuid())
                .ok_or_else(|| AppError::conflict("期初往来单位不存在"))?;
            let has_role = match line.kind.required_partner_role() {
                PartnerRole::Customer => *is_customer,
                PartnerRole::Supplier => *is_supplier,
            };
            if !active || !has_role {
                return Err(AppError::conflict(
                    "期初往来单位已停用或不具备该余额方向所需的客户/供应商角色",
                ));
            }
        }
    }

    let mut units = HashMap::new();
    if !product_ids.is_empty() {
        let mut query = QueryBuilder::new(
            "SELECT u.product_id, u.id, u.name, u.factor_to_base, u.is_base, u.active FROM products p JOIN product_units u ON u.tenant_id=p.tenant_id AND u.id=p.base_unit_id WHERE p.tenant_id = ",
        );
        query.push_bind(tenant.to_string());
        query.push(" AND p.id IN (");
        let mut separated = query.separated(", ");
        for id in &product_ids {
            separated.push_bind(id.to_string());
        }
        query.push(")");
        let rows = query
            .build()
            .fetch_all(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        if rows.len() != product_ids.len() {
            return Err(AppError::validation("期初商品基准单位不存在"));
        }
        for row in rows {
            let factor = decimal(&row, "factor_to_base")?;
            if !boolean(&row, "active")? || !boolean(&row, "is_base")? || factor != Decimal::ONE {
                return Err(AppError::validation("期初商品基准单位已停用或换算率无效"));
            }
            units.insert(
                ProductId::from_uuid(uuid_value(&text(&row, "product_id")?)?),
                UnitSnapshot {
                    unit_id: Some(uuid_value(&text(&row, "id")?)?.into()),
                    name: text(&row, "name")?,
                    factor,
                },
            );
        }
    }
    Ok(units)
}

async fn load_product_sku_bindings(
    tx: &mut SqliteConnection,
    initialization: &OpeningInitialization,
) -> Result<HashMap<Uuid, Uuid>, AppError> {
    let tenant = initialization.tenant_id.to_string();
    let product_ids: HashSet<Uuid> = initialization
        .stock_lines
        .iter()
        .map(|line| line.product_id.as_uuid())
        .collect();
    if product_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut query =
        QueryBuilder::new("SELECT product_id, sku_id FROM product_sku_bindings WHERE tenant_id = ");
    query.push_bind(&tenant);
    query.push(" AND product_id IN (");
    let mut separated = query.separated(", ");
    for id in &product_ids {
        separated.push_bind(id.to_string());
    }
    query.push(")");
    let rows = query
        .build()
        .fetch_all(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    let map: HashMap<Uuid, Uuid> = rows
        .iter()
        .map(|row| {
            (
                uuid(row, "product_id").unwrap(),
                uuid(row, "sku_id").unwrap(),
            )
        })
        .collect();

    let missing: Vec<Uuid> = product_ids
        .iter()
        .copied()
        .filter(|id| !map.contains_key(id))
        .collect();
    if !missing.is_empty() {
        let missing_strs: Vec<String> = missing.iter().map(Uuid::to_string).collect();
        return Err(AppError::validation(format!(
            "以下期初商品尚未绑定 SKU，请先执行商品关联绑定：{}",
            missing_strs.join(", ")
        )));
    }
    Ok(map)
}

fn push_uuid_filter(query: &mut QueryBuilder<Sqlite>, ids: &HashSet<Uuid>) {
    query.push(" AND id IN (");
    let mut separated = query.separated(", ");
    for id in ids {
        separated.push_bind(id.to_string());
    }
    query.push(")");
}

fn parse_uuid_set(values: Vec<String>) -> Result<HashSet<Uuid>, AppError> {
    values.into_iter().map(|value| uuid_value(&value)).collect()
}

fn uuid_value(value: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(value).map_err(|error| AppError::infrastructure(format!("无效 UUID: {error}")))
}

async fn insert_movement(
    tx: &mut SqliteConnection,
    movement: &StockMovement,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO stock_movements (id, tenant_id, warehouse_id, product_id, movement_type, quantity, input_quantity, unit_id, unit_name_snapshot, unit_factor, balance_after, reference_type, reference_id, note, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
    )
    .bind(movement.id.to_string())
    .bind(movement.tenant_id.to_string())
    .bind(movement.warehouse_id.to_string())
    .bind(movement.product_id.to_string())
    .bind(movement.movement_type.as_str())
    .bind(movement.quantity.to_string())
    .bind(movement.input_quantity.to_string())
    .bind(movement.unit_id.map(|id| id.to_string()))
    .bind(&movement.unit_name_snapshot)
    .bind(movement.unit_factor.to_string())
    .bind(movement.balance_after.to_string())
    .bind(&movement.reference_type)
    .bind(&movement.reference_id)
    .bind(&movement.note)
    .bind(timestamp(movement.created_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

/// Convert a Decimal quantity (e.g. "10.2500") to INTEGER 4-decimal fixed-point: "102500".
fn decimal_to_qty_int(value: Decimal) -> Result<i64, AppError> {
    let scaled = (value * Decimal::new(10_000, 0)).round_dp(0);
    let i: i64 = scaled
        .try_into()
        .map_err(|_| AppError::infrastructure(format!("quantity 超出整数范围: {scaled}")))?;
    Ok(i)
}

/// Convert a Decimal unit cost (e.g. "12.345600") to INTEGER 6-decimal fixed-point: "12345600".
fn decimal_to_cost_int(value: Decimal) -> Result<i64, AppError> {
    let scaled = (value * Decimal::new(1_000_000, 0)).round_dp(0);
    let i: i64 = scaled
        .try_into()
        .map_err(|_| AppError::infrastructure(format!("unit_cost 超出整数范围: {scaled}")))?;
    Ok(i)
}
