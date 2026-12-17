use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::{Decimal, prelude::RoundingStrategy};
use sqlx::{AssertSqlSafe, Row, SqliteConnection, SqlitePool};
use uuid::Uuid;

use jxc_application::{
    AppError, CategoryWritePort, InventoryWritePort, MasterDataWritePort, NamingWritePort,
    PriceStrategyWritePort, ProductBarcodeWritePort, ProductPartnerLinkWritePort,
    ProductUnitWritePort, PurchaseOrderWritePort, SalesOrderWritePort, category_table,
    naming_goods_column, naming_tables,
};
use jxc_domain::*;

use crate::{
    error::InfraError,
    mapping::{parse_purchase_status, parse_sales_status},
    master_data_audit_sqlite::append_snapshot_audit,
    sqlite::{
        catalog::{map_alias, map_barcode, map_category, map_link},
        price_strategy::map_strategy,
        support::{
            datetime, decimal, optional_datetime, optional_text, optional_uuid, text, timestamp,
            uuid,
        },
    },
};

pub struct SqliteMasterDataWriter {
    pool: SqlitePool,
}

impl SqliteMasterDataWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl MasterDataWritePort for SqliteMasterDataWriter {
    async fn create_product(
        &self,
        product: &Product,
        actor: UserId,
        key: &str,
    ) -> Result<Product, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            product.tenant_id,
            key,
            "product.create",
            "product",
            &product.sku,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, sku, name, specification, unit, base_unit_id, category_id, purchase_allowed, sales_allowed, production_consumable, manufactured, unit_group_id, reference_purchase_price, reference_sale_price, minimum_stock, maximum_stock, track_inventory, allow_negative_stock, tax_rate, note, active, created_at, updated_at, image_url FROM products WHERE tenant_id=?1 AND sku=?2",
            )
            .bind(product.tenant_id.to_string())
            .bind(&product.sku)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::conflict("幂等键已用于其他商品创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_product(&row);
        }
        sqlx::query(
            "INSERT INTO products (id, tenant_id, sku, name, specification, unit, base_unit_id, category_id, purchase_allowed, sales_allowed, production_consumable, manufactured, unit_group_id, reference_purchase_price, reference_sale_price, minimum_stock, maximum_stock, track_inventory, allow_negative_stock, tax_rate, note, active, created_at, updated_at, image_url) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25)",
        )
        .bind(product.id.to_string())
        .bind(product.tenant_id.to_string())
        .bind(&product.sku)
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(product.base_unit_id.to_string())
        .bind(product.category_id.map(|id| id.to_string()))
        .bind(i64::from(product.attributes.purchase_allowed))
        .bind(i64::from(product.attributes.sales_allowed))
        .bind(i64::from(product.attributes.production_consumable))
        .bind(i64::from(product.attributes.manufactured))
        .bind(product.attributes.unit_group_id.map(|id| id.to_string()))
        .bind(product.attributes.reference_purchase_price.map(|value| value.to_string()))
        .bind(product.attributes.reference_sale_price.map(|value| value.to_string()))
        .bind(product.attributes.minimum_stock.map(|value| value.to_string()))
        .bind(product.attributes.maximum_stock.map(|value| value.to_string()))
        .bind(i64::from(product.attributes.track_inventory))
        .bind(i64::from(product.attributes.allow_negative_stock))
        .bind(product.attributes.tax_rate.to_string())
        .bind(&product.attributes.note)
        .bind(i64::from(product.active))
        .bind(timestamp(product.created_at))
        .bind(timestamp(product.updated_at))
        .bind(&product.image_url)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        sqlx::query(
            "INSERT INTO product_units (id, tenant_id, product_id, name, factor_to_base, is_base, active, created_at, updated_at) VALUES (?1,?2,?3,?4,'1',1,1,?5,?6)",
        )
        .bind(product.base_unit_id.to_string())
        .bind(product.tenant_id.to_string())
        .bind(product.id.to_string())
        .bind(&product.unit)
        .bind(timestamp(product.created_at))
        .bind(timestamp(product.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        append_snapshot_audit(
            &mut tx,
            None,
            Some(product),
            product.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::Product,
            product.id.as_uuid(),
            key,
            product.created_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(product.clone())
    }

    async fn update_product(
        &self,
        product: &Product,
        changed_by: Option<UserId>,
        sync_to_goods: bool,
        sync_fields: Option<&[jxc_domain::GoodsSyncField]>,
        key: &str,
    ) -> Result<Product, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = product.id.to_string();
        let inserted = reserve_idempotency(
            &mut tx,
            product.tenant_id,
            key,
            "product.update",
            "product",
            &reference,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, sku, name, specification, unit, base_unit_id, category_id, purchase_allowed, sales_allowed, production_consumable, manufactured, unit_group_id, reference_purchase_price, reference_sale_price, minimum_stock, maximum_stock, track_inventory, allow_negative_stock, tax_rate, note, active, created_at, updated_at, image_url FROM products WHERE tenant_id=?1 AND id=?2",
            )
            .bind(product.tenant_id.to_string())
            .bind(product.id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::from(DomainError::not_found("商品不存在")))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_product(&row);
        }
        let previous = load_product_for_audit(&mut tx, product.tenant_id, product.id).await?;
        let old_name = previous.name.clone();
        sqlx::query(
            "UPDATE products SET name=?3, specification=?4, unit=?5, active=?6, category_id=?7, purchase_allowed=?8, sales_allowed=?9, production_consumable=?10, manufactured=?11, unit_group_id=?12, reference_purchase_price=?13, reference_sale_price=?14, minimum_stock=?15, maximum_stock=?16, track_inventory=?17, allow_negative_stock=?18, tax_rate=?19, note=?20, updated_at=?21, image_url=?22 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(product.tenant_id.to_string())
        .bind(product.id.to_string())
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(i64::from(product.active))
        .bind(product.category_id.map(|id| id.to_string()))
        .bind(i64::from(product.attributes.purchase_allowed))
        .bind(i64::from(product.attributes.sales_allowed))
        .bind(i64::from(product.attributes.production_consumable))
        .bind(i64::from(product.attributes.manufactured))
        .bind(product.attributes.unit_group_id.map(|id| id.to_string()))
        .bind(product.attributes.reference_purchase_price.map(|value| value.to_string()))
        .bind(product.attributes.reference_sale_price.map(|value| value.to_string()))
        .bind(product.attributes.minimum_stock.map(|value| value.to_string()))
        .bind(product.attributes.maximum_stock.map(|value| value.to_string()))
        .bind(i64::from(product.attributes.track_inventory))
        .bind(i64::from(product.attributes.allow_negative_stock))
        .bind(product.attributes.tax_rate.to_string())
        .bind(&product.attributes.note)
        .bind(timestamp(product.updated_at))
        .bind(&product.image_url)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        sqlx::query("UPDATE product_units SET name=?3, updated_at=?4 WHERE tenant_id=?1 AND id=?2 AND is_base=1")
            .bind(product.tenant_id.to_string()).bind(product.base_unit_id.to_string()).bind(&product.unit)
            .bind(timestamp(product.updated_at)).execute(&mut *tx).await.map_err(InfraError::from)?;
        if old_name != product.name {
            let alias = Alias::renamed(
                product.tenant_id,
                NameOwnerKind::Product,
                product.id.as_uuid(),
                old_name,
                changed_by,
                product.updated_at,
            )?;
            append_rename_alias(&mut tx, &alias).await?;
        }
        if let Some(actor) = changed_by {
            let operation = if previous.active && !product.active {
                MasterDataAuditOperation::Deactivate
            } else if !previous.active && product.active {
                MasterDataAuditOperation::Activate
            } else {
                MasterDataAuditOperation::Update
            };
            append_snapshot_audit(
                &mut tx,
                Some(&previous),
                Some(product),
                product.tenant_id,
                actor,
                operation,
                MasterDataAuditTargetType::Product,
                product.id.as_uuid(),
                key,
                product.updated_at,
                &["created_at", "updated_at"],
            )
            .await?;
        }
        if sync_to_goods {
            crate::goods_sqlite::sync_goods_from_product_update_tx(
                &mut tx,
                &previous,
                product,
                sync_fields,
                changed_by,
                key,
            )
            .await?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(product.clone())
    }

    async fn create_warehouse(
        &self,
        warehouse: &Warehouse,
        key: &str,
    ) -> Result<Warehouse, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            warehouse.tenant_id,
            key,
            "warehouse.create",
            "warehouse",
            &warehouse.code,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, code, name, address, category_id, warehouse_type, manager_id, counts_for_availability, note, active, created_at, updated_at FROM warehouses WHERE tenant_id=?1 AND code=?2",
            )
            .bind(warehouse.tenant_id.to_string())
            .bind(&warehouse.code)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::conflict("幂等键已用于其他仓库创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_warehouse(&row);
        }
        sqlx::query(
            "INSERT INTO warehouses (id, tenant_id, code, name, address, category_id, warehouse_type, manager_id, counts_for_availability, note, active, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        )
        .bind(warehouse.id.to_string())
        .bind(warehouse.tenant_id.to_string())
        .bind(&warehouse.code)
        .bind(&warehouse.name)
        .bind(&warehouse.address)
        .bind(warehouse.category_id.map(|id| id.to_string()))
        .bind(&warehouse.attributes.warehouse_type)
        .bind(warehouse.attributes.manager_id.map(|id| id.to_string()))
        .bind(i64::from(warehouse.attributes.counts_for_availability))
        .bind(&warehouse.attributes.note)
        .bind(i64::from(warehouse.active))
        .bind(timestamp(warehouse.created_at))
        .bind(timestamp(warehouse.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(warehouse.clone())
    }

    async fn update_warehouse(
        &self,
        warehouse: &Warehouse,
        changed_by: Option<UserId>,
        key: &str,
    ) -> Result<Warehouse, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = warehouse.id.to_string();
        let inserted = reserve_idempotency(
            &mut tx,
            warehouse.tenant_id,
            key,
            "warehouse.update",
            "warehouse",
            &reference,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, code, name, address, category_id, warehouse_type, manager_id, counts_for_availability, note, active, created_at, updated_at FROM warehouses WHERE tenant_id=?1 AND id=?2",
            )
            .bind(warehouse.tenant_id.to_string())
            .bind(warehouse.id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::from(DomainError::not_found("仓库不存在")))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_warehouse(&row);
        }
        let old_row = sqlx::query("SELECT name FROM warehouses WHERE tenant_id=?1 AND id=?2")
            .bind(warehouse.tenant_id.to_string())
            .bind(warehouse.id.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        let old_name = text(&old_row, "name")?;
        sqlx::query(
            "UPDATE warehouses SET name=?3, address=?4, active=?5, category_id=?6, warehouse_type=?7, manager_id=?8, counts_for_availability=?9, note=?10, updated_at=?11 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(warehouse.tenant_id.to_string())
        .bind(warehouse.id.to_string())
        .bind(&warehouse.name)
        .bind(&warehouse.address)
        .bind(i64::from(warehouse.active))
        .bind(warehouse.category_id.map(|id| id.to_string()))
        .bind(&warehouse.attributes.warehouse_type)
        .bind(warehouse.attributes.manager_id.map(|id| id.to_string()))
        .bind(i64::from(warehouse.attributes.counts_for_availability))
        .bind(&warehouse.attributes.note)
        .bind(timestamp(warehouse.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if old_name != warehouse.name {
            let alias = Alias::renamed(
                warehouse.tenant_id,
                NameOwnerKind::Warehouse,
                warehouse.id.as_uuid(),
                old_name,
                changed_by,
                warehouse.updated_at,
            )?;
            append_rename_alias(&mut tx, &alias).await?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(warehouse.clone())
    }

    async fn create_partner(&self, partner: &Partner, key: &str) -> Result<Partner, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = format!("{}:{}", partner.kind.as_str(), partner.code);
        let inserted = reserve_idempotency(
            &mut tx,
            partner.tenant_id,
            key,
            "partner.create",
            "partner",
            &reference,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, kind, is_supplier, is_customer, category_id, address, taxpayer_type, tax_number, invoice_address, invoice_phone, bank_account, credit_limit, payment_term_days, region_id, note, code, name, contact_name, phone, active, created_at, updated_at FROM partners WHERE tenant_id=?1 AND kind=?2 AND code=?3",
            )
            .bind(partner.tenant_id.to_string())
            .bind(partner.kind.as_str())
            .bind(&partner.code)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::conflict("幂等键已用于其他往来单位创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_partner(&row);
        }
        sqlx::query(
            "INSERT INTO partners (id, tenant_id, kind, is_supplier, is_customer, category_id, address, taxpayer_type, tax_number, invoice_address, invoice_phone, bank_account, credit_limit, payment_term_days, region_id, note, code, name, contact_name, phone, active, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23)"
        )
        .bind(partner.id.to_string())
        .bind(partner.tenant_id.to_string())
        .bind(partner.kind.as_str())
        .bind(i64::from(partner.has_role(PartnerRole::Supplier)))
        .bind(i64::from(partner.has_role(PartnerRole::Customer)))
        .bind(partner.category_id.map(|id| id.to_string()))
        .bind(&partner.attributes.address)
        .bind(&partner.attributes.taxpayer_type)
        .bind(&partner.attributes.tax_number)
        .bind(&partner.attributes.invoice_address)
        .bind(&partner.attributes.invoice_phone)
        .bind(&partner.attributes.bank_account)
        .bind(partner.attributes.credit_limit.map(|value| value.to_string()))
        .bind(partner.attributes.payment_term_days)
        .bind(partner.attributes.region_id.map(|id| id.to_string()))
        .bind(&partner.attributes.note)
        .bind(&partner.code)
        .bind(&partner.name)
        .bind(&partner.contact_name)
        .bind(&partner.phone)
        .bind(i64::from(partner.active))
        .bind(timestamp(partner.created_at))
        .bind(timestamp(partner.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(partner.clone())
    }

    async fn update_partner(
        &self,
        partner: &Partner,
        changed_by: Option<UserId>,
        key: &str,
    ) -> Result<Partner, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = partner.id.to_string();
        let inserted = reserve_idempotency(
            &mut tx,
            partner.tenant_id,
            key,
            "partner.update",
            "partner",
            &reference,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, kind, is_supplier, is_customer, category_id, address, taxpayer_type, tax_number, invoice_address, invoice_phone, bank_account, credit_limit, payment_term_days, region_id, note, code, name, contact_name, phone, active, created_at, updated_at FROM partners WHERE tenant_id=?1 AND id=?2",
            )
            .bind(partner.tenant_id.to_string())
            .bind(partner.id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::from(DomainError::not_found("往来单位不存在")))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_partner(&row);
        }
        let old_row = sqlx::query("SELECT name FROM partners WHERE tenant_id=?1 AND id=?2")
            .bind(partner.tenant_id.to_string())
            .bind(partner.id.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        let old_name = text(&old_row, "name")?;
        sqlx::query(
            "UPDATE partners SET name=?3, contact_name=?4, phone=?5, active=?6, is_supplier=?7, is_customer=?8, kind=?9, category_id=?10, address=?11, taxpayer_type=?12, tax_number=?13, invoice_address=?14, invoice_phone=?15, bank_account=?16, credit_limit=?17, payment_term_days=?18, region_id=?19, note=?20, updated_at=?21 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(partner.tenant_id.to_string())
        .bind(partner.id.to_string())
        .bind(&partner.name)
        .bind(&partner.contact_name)
        .bind(&partner.phone)
        .bind(i64::from(partner.active))
        .bind(i64::from(partner.has_role(PartnerRole::Supplier)))
        .bind(i64::from(partner.has_role(PartnerRole::Customer)))
        .bind(partner.kind.as_str())
        .bind(partner.category_id.map(|id| id.to_string()))
        .bind(&partner.attributes.address)
        .bind(&partner.attributes.taxpayer_type)
        .bind(&partner.attributes.tax_number)
        .bind(&partner.attributes.invoice_address)
        .bind(&partner.attributes.invoice_phone)
        .bind(&partner.attributes.bank_account)
        .bind(partner.attributes.credit_limit.map(|value| value.to_string()))
        .bind(partner.attributes.payment_term_days)
        .bind(partner.attributes.region_id.map(|id| id.to_string()))
        .bind(&partner.attributes.note)
        .bind(timestamp(partner.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if old_name != partner.name {
            let alias = Alias::renamed(
                partner.tenant_id,
                NameOwnerKind::Partner,
                partner.id.as_uuid(),
                old_name,
                changed_by,
                partner.updated_at,
            )?;
            append_rename_alias(&mut tx, &alias).await?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(partner.clone())
    }
}

pub struct SqlitePurchaseOrderWriter {
    pool: SqlitePool,
}

impl SqlitePurchaseOrderWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PurchaseOrderWritePort for SqlitePurchaseOrderWriter {
    async fn create(
        &self,
        order: &PurchaseOrder,
        event: &DomainEvent,
        idempotency_key: &str,
    ) -> Result<PurchaseOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((reference_type, reference)) = find_idempotency_reference(
            &mut tx,
            order.tenant_id,
            idempotency_key,
            "purchase_order.create",
        )
        .await?
        {
            if reference_type != "purchase_order" {
                return Err(AppError::conflict("幂等键已被其他对象使用"));
            }
            let id = Uuid::parse_str(&reference)
                .map_err(|error| AppError::infrastructure(error.to_string()))?;
            let existing =
                load_purchase_order(&mut tx, order.tenant_id, PurchaseOrderId::from_uuid(id))
                    .await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        if !reserve_idempotency(
            &mut tx,
            order.tenant_id,
            idempotency_key,
            "purchase_order.create",
            "purchase_order",
            &order.id.to_string(),
        )
        .await?
        {
            return Err(AppError::conflict("幂等键已用于其他采购单创建请求"));
        }
        insert_purchase_order(&mut tx, order).await?;
        for line in &order.lines {
            sqlx::query(
                "INSERT INTO purchase_order_lines (id, tenant_id, order_id, product_id, quantity, received_quantity, unit_price, unit_id, unit_name_snapshot, unit_factor, base_quantity, received_base_quantity, partner_product_name, partner_product_code) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            )
            .bind(line.id.to_string())
            .bind(order.tenant_id.to_string())
            .bind(order.id.to_string())
            .bind(line.product_id.to_string())
            .bind(line.quantity.to_string())
            .bind(line.received_quantity.to_string())
            .bind(line.unit_price.to_string())
            .bind(line.unit_id.map(|id| id.to_string()))
            .bind(&line.unit_name_snapshot)
            .bind(line.unit_factor.to_string())
            .bind(line.base_quantity.to_string())
            .bind(line.received_base_quantity.to_string())
            .bind(&line.partner_product_name)
            .bind(&line.partner_product_code)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        insert_outbox(&mut tx, event).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order.clone())
    }

    async fn submit(
        &self,
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        idempotency_key: &str,
    ) -> Result<PurchaseOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((operation, reference_type, reference)) =
            find_idempotency_record(&mut tx, tenant_id, idempotency_key).await?
        {
            if reference_type != "purchase_order"
                || reference != order_id.to_string()
                || !operation.ends_with("_to_submitted")
            {
                return Err(AppError::conflict("幂等键已被其他采购单操作使用"));
            }
            let order = load_purchase_order(&mut tx, tenant_id, order_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }
        let row = load_purchase_order_row(&mut tx, tenant_id, order_id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("采购单不存在")))?;
        let mut order = map_purchase_order(&row)?;
        order.lines = load_purchase_lines(&mut tx, tenant_id, order_id).await?;
        let expected_status = order.status;
        let operation =
            transition_operation("purchase_order", expected_status.as_str(), "submitted");
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            &operation,
            "purchase_order",
            &order_id.to_string(),
        )
        .await?;
        order.submit()?;
        update_purchase_order(&mut tx, &order).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order)
    }

    async fn cancel(
        &self,
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        idempotency_key: &str,
    ) -> Result<PurchaseOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((operation, reference_type, reference)) =
            find_idempotency_record(&mut tx, tenant_id, idempotency_key).await?
        {
            if reference_type != "purchase_order"
                || reference != order_id.to_string()
                || !operation.ends_with("_to_cancelled")
            {
                return Err(AppError::conflict("幂等键已被其他采购单操作使用"));
            }
            let order = load_purchase_order(&mut tx, tenant_id, order_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }
        let row = load_purchase_order_row(&mut tx, tenant_id, order_id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("采购单不存在")))?;
        let mut order = map_purchase_order(&row)?;
        order.lines = load_purchase_lines(&mut tx, tenant_id, order_id).await?;
        let expected_status = order.status;
        let operation =
            transition_operation("purchase_order", expected_status.as_str(), "cancelled");
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            &operation,
            "purchase_order",
            &order_id.to_string(),
        )
        .await?;
        order.cancel()?;
        update_purchase_order(&mut tx, &order).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order)
    }

    async fn receive(
        &self,
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        receipts: &[ReceiptLine],
        idempotency_key: &str,
    ) -> Result<PurchaseOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let row = load_purchase_order_row(&mut tx, tenant_id, order_id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("采购单不存在")))?;
        if let Some((reference_type, reference)) = find_idempotency_reference(
            &mut tx,
            tenant_id,
            idempotency_key,
            "purchase_order.receive",
        )
        .await?
        {
            if reference_type != "purchase_order" || reference != order_id.to_string() {
                return Err(AppError::conflict("幂等键已被其他采购单操作使用"));
            }
            let order = load_purchase_order(&mut tx, tenant_id, order_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }

        let mut order = map_purchase_order(&row)?;
        order.lines = load_purchase_lines(&mut tx, tenant_id, order_id).await?;
        let event = order.receive(receipts)?;
        update_purchase_order(&mut tx, &order).await?;
        for line in &order.lines {
            sqlx::query(
                "UPDATE purchase_order_lines SET received_quantity=?3, received_base_quantity=?4 WHERE tenant_id=?1 AND id=?2",
            )
            .bind(tenant_id.to_string())
            .bind(line.id.to_string())
            .bind(line.received_quantity.to_string())
            .bind(line.received_base_quantity.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        if let DomainEvent::PurchaseReceived {
            warehouse_id,
            lines,
            ..
        } = &event
        {
            let mut lines = lines.clone();
            lines.sort_by(|left, right| {
                left.product_id
                    .as_uuid()
                    .cmp(&right.product_id.as_uuid())
                    .then_with(|| left.line_id.cmp(&right.line_id))
            });
            for line in lines {
                let order_line = order
                    .lines
                    .iter()
                    .find(|order_line| {
                        line.line_id
                            .as_ref()
                            .is_some_and(|id| id == &order_line.id.to_string())
                            || (line.line_id.is_none() && order_line.product_id == line.product_id)
                    })
                    .ok_or_else(|| AppError::from(DomainError::not_found("采购单明细不存在")))?;
                let stock_quantity =
                    StockQuantity::new(parse_decimal(&line.quantity)?, order_line.unit_snapshot())?;
                let line_amount = order_line
                    .unit_price
                    .checked_mul(stock_quantity.input_quantity)
                    .ok_or_else(|| AppError::validation("收货金额超出范围"))?;
                let base_unit_price = line_amount
                    .checked_div(stock_quantity.base_quantity)
                    .ok_or_else(|| AppError::validation("基本单位价格超出范围"))?
                    .round_dp_with_strategy(6, RoundingStrategy::MidpointAwayFromZero);
                post_legacy_order_line(
                    &mut tx,
                    tenant_id,
                    *warehouse_id,
                    line.product_id,
                    base_unit_price,
                    stock_quantity.base_quantity,
                    LegacyOrderPosting {
                        kind: LegacyOrderKind::Purchase,
                        order_id: order_id.as_uuid(),
                        order_no: &order.order_no,
                        order_line_id: &order_line.id.to_string(),
                        request_key: idempotency_key,
                        line_id: line.line_id.as_deref(),
                        planned_base_quantity: order_line.base_quantity,
                    },
                )
                .await?;
            }
        }
        insert_outbox(&mut tx, &event).await?;
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            "purchase_order.receive",
            "purchase_order",
            &order_id.to_string(),
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order)
    }

    async fn close_short(
        &self,
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        operator: UserId,
        reason: &str,
        idempotency_key: &str,
    ) -> Result<PurchaseOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((operation, reference_type, reference)) =
            find_idempotency_record(&mut tx, tenant_id, idempotency_key).await?
        {
            if reference_type != "purchase_order"
                || reference != order_id.to_string()
                || !operation.ends_with("_to_closed_short")
            {
                return Err(AppError::conflict("幂等键已被其他采购单操作使用"));
            }
            let order = load_purchase_order(&mut tx, tenant_id, order_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }
        let row = load_purchase_order_row(&mut tx, tenant_id, order_id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("采购单不存在")))?;
        let mut order = map_purchase_order(&row)?;
        order.lines = load_purchase_lines(&mut tx, tenant_id, order_id).await?;
        let expected_status = order.status;
        let operation =
            transition_operation("purchase_order", expected_status.as_str(), "closed_short");
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            &operation,
            "purchase_order",
            &order_id.to_string(),
        )
        .await?;
        let shortages = order.close_short(reason, operator)?;
        update_purchase_order(&mut tx, &order).await?;
        for (line_id, remaining) in shortages {
            let line = order
                .lines
                .iter()
                .find(|line| line.id == line_id)
                .expect("shortage line belongs to order");
            let detail = serde_json::json!({
                "order_no": order.order_no,
                "reason": order.close_reason,
                "line_id": line.id.to_string(),
                "product_id": line.product_id.to_string(),
                "ordered_quantity": line.quantity,
                "received_quantity": line.received_quantity,
                "remaining_quantity": remaining,
                "unit_name_snapshot": line.unit_name_snapshot,
            });
            sqlx::query(
                "INSERT INTO audit_logs \
                 (id,tenant_id,user_id,action,object_type,object_id,detail) \
                 VALUES (?1,?2,?3,'purchase_order.short_close','purchase_order',?4,?5)",
            )
            .bind(uuid::Uuid::now_v7().to_string())
            .bind(tenant_id.to_string())
            .bind(operator.to_string())
            .bind(order_id.to_string())
            .bind(serde_json::to_string(&detail).map_err(InfraError::message)?)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order)
    }
}

pub struct SqliteSalesOrderWriter {
    pool: SqlitePool,
}

impl SqliteSalesOrderWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SalesOrderWritePort for SqliteSalesOrderWriter {
    async fn create(
        &self,
        order: &SalesOrder,
        event: &DomainEvent,
        idempotency_key: &str,
    ) -> Result<SalesOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((reference_type, reference)) = find_idempotency_reference(
            &mut tx,
            order.tenant_id,
            idempotency_key,
            "sales_order.create",
        )
        .await?
        {
            if reference_type != "sales_order" {
                return Err(AppError::conflict("幂等键已被其他对象使用"));
            }
            let id = Uuid::parse_str(&reference)
                .map_err(|error| AppError::infrastructure(error.to_string()))?;
            let existing =
                load_sales_order(&mut tx, order.tenant_id, SalesOrderId::from_uuid(id)).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        if !reserve_idempotency(
            &mut tx,
            order.tenant_id,
            idempotency_key,
            "sales_order.create",
            "sales_order",
            &order.id.to_string(),
        )
        .await?
        {
            return Err(AppError::conflict("幂等键已用于其他销售单创建请求"));
        }
        insert_sales_order(&mut tx, order).await?;
        for line in &order.lines {
            sqlx::query(
                "INSERT INTO sales_order_lines (id, tenant_id, order_id, product_id, quantity, shipped_quantity, unit_price, unit_id, unit_name_snapshot, unit_factor, base_quantity, shipped_base_quantity, partner_product_name, partner_product_code) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            )
            .bind(line.id.to_string())
            .bind(order.tenant_id.to_string())
            .bind(order.id.to_string())
            .bind(line.product_id.to_string())
            .bind(line.quantity.to_string())
            .bind(line.shipped_quantity.to_string())
            .bind(line.unit_price.to_string())
            .bind(line.unit_id.map(|id| id.to_string()))
            .bind(&line.unit_name_snapshot)
            .bind(line.unit_factor.to_string())
            .bind(line.base_quantity.to_string())
            .bind(line.shipped_base_quantity.to_string())
            .bind(&line.partner_product_name)
            .bind(&line.partner_product_code)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        insert_outbox(&mut tx, event).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order.clone())
    }

    async fn submit(
        &self,
        tenant_id: TenantId,
        order_id: SalesOrderId,
        idempotency_key: &str,
    ) -> Result<SalesOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((operation, reference_type, reference)) =
            find_idempotency_record(&mut tx, tenant_id, idempotency_key).await?
        {
            if reference_type != "sales_order"
                || reference != order_id.to_string()
                || !operation.ends_with("_to_submitted")
            {
                return Err(AppError::conflict("幂等键已被其他销售单操作使用"));
            }
            let order = load_sales_order(&mut tx, tenant_id, order_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }
        let row = load_sales_order_row(&mut tx, tenant_id, order_id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("销售单不存在")))?;
        let mut order = map_sales_order(&row)?;
        order.lines = load_sales_lines(&mut tx, tenant_id, order_id).await?;
        let expected_status = order.status;
        let operation = transition_operation("sales_order", expected_status.as_str(), "submitted");
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            &operation,
            "sales_order",
            &order_id.to_string(),
        )
        .await?;
        order.submit()?;
        update_sales_order(&mut tx, &order).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order)
    }

    async fn cancel(
        &self,
        tenant_id: TenantId,
        order_id: SalesOrderId,
        idempotency_key: &str,
    ) -> Result<SalesOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((operation, reference_type, reference)) =
            find_idempotency_record(&mut tx, tenant_id, idempotency_key).await?
        {
            if reference_type != "sales_order"
                || reference != order_id.to_string()
                || !operation.ends_with("_to_cancelled")
            {
                return Err(AppError::conflict("幂等键已被其他销售单操作使用"));
            }
            let order = load_sales_order(&mut tx, tenant_id, order_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }
        let row = load_sales_order_row(&mut tx, tenant_id, order_id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("销售单不存在")))?;
        let mut order = map_sales_order(&row)?;
        order.lines = load_sales_lines(&mut tx, tenant_id, order_id).await?;
        let expected_status = order.status;
        let operation = transition_operation("sales_order", expected_status.as_str(), "cancelled");
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            &operation,
            "sales_order",
            &order_id.to_string(),
        )
        .await?;
        order.cancel()?;
        update_sales_order(&mut tx, &order).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order)
    }

    async fn ship(
        &self,
        tenant_id: TenantId,
        order_id: SalesOrderId,
        shipments: &[ShipmentLine],
        idempotency_key: &str,
    ) -> Result<SalesOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let row = load_sales_order_row(&mut tx, tenant_id, order_id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("销售单不存在")))?;
        if let Some((reference_type, reference)) =
            find_idempotency_reference(&mut tx, tenant_id, idempotency_key, "sales_order.ship")
                .await?
        {
            if reference_type != "sales_order" || reference != order_id.to_string() {
                return Err(AppError::conflict("幂等键已被其他销售单操作使用"));
            }
            let order = load_sales_order(&mut tx, tenant_id, order_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }

        let mut order = map_sales_order(&row)?;
        order.lines = load_sales_lines(&mut tx, tenant_id, order_id).await?;
        let event = order.ship(shipments)?;
        update_sales_order(&mut tx, &order).await?;
        for line in &order.lines {
            sqlx::query(
                "UPDATE sales_order_lines SET shipped_quantity=?3, shipped_base_quantity=?4 WHERE tenant_id=?1 AND id=?2",
            )
            .bind(tenant_id.to_string())
            .bind(line.id.to_string())
            .bind(line.shipped_quantity.to_string())
            .bind(line.shipped_base_quantity.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        if let DomainEvent::SalesShipped {
            warehouse_id,
            lines,
            ..
        } = &event
        {
            let mut lines = lines.clone();
            lines.sort_by(|left, right| {
                left.product_id
                    .as_uuid()
                    .cmp(&right.product_id.as_uuid())
                    .then_with(|| left.line_id.cmp(&right.line_id))
            });
            for line in lines {
                let order_line = order
                    .lines
                    .iter()
                    .find(|order_line| {
                        line.line_id
                            .as_ref()
                            .is_some_and(|id| id == &order_line.id.to_string())
                            || (line.line_id.is_none() && order_line.product_id == line.product_id)
                    })
                    .ok_or_else(|| AppError::from(DomainError::not_found("销售单明细不存在")))?;
                let stock_quantity =
                    StockQuantity::new(parse_decimal(&line.quantity)?, order_line.unit_snapshot())?;
                let line_amount = order_line
                    .unit_price
                    .checked_mul(stock_quantity.input_quantity)
                    .ok_or_else(|| AppError::validation("发货金额超出范围"))?;
                let base_unit_price = line_amount
                    .checked_div(stock_quantity.base_quantity)
                    .ok_or_else(|| AppError::validation("基本单位价格超出范围"))?
                    .round_dp_with_strategy(6, RoundingStrategy::MidpointAwayFromZero);
                post_legacy_order_line(
                    &mut tx,
                    tenant_id,
                    *warehouse_id,
                    line.product_id,
                    base_unit_price,
                    stock_quantity.base_quantity,
                    LegacyOrderPosting {
                        kind: LegacyOrderKind::Sales,
                        order_id: order_id.as_uuid(),
                        order_no: &order.order_no,
                        order_line_id: &order_line.id.to_string(),
                        request_key: idempotency_key,
                        line_id: line.line_id.as_deref(),
                        planned_base_quantity: order_line.base_quantity,
                    },
                )
                .await?;
            }
        }
        insert_outbox(&mut tx, &event).await?;
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            "sales_order.ship",
            "sales_order",
            &order_id.to_string(),
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order)
    }
}

pub struct SqliteInventoryWriter {
    pool: SqlitePool,
}

impl SqliteInventoryWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl InventoryWritePort for SqliteInventoryWriter {
    async fn adjust(
        &self,
        tenant_id: TenantId,
        warehouse_id: WarehouseId,
        product_id: ProductId,
        quantity: Decimal,
        unit_id: Option<ProductUnitId>,
        note: Option<String>,
        idempotency_key: &str,
    ) -> Result<StockBalance, AppError> {
        if quantity == Decimal::ZERO {
            return Err(AppError::from(DomainError::validation(
                "库存调整数量不能为 0",
            )));
        }
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((reference_type, reference)) =
            find_idempotency_reference(&mut tx, tenant_id, idempotency_key, "stock.adjust").await?
        {
            if reference_type != "stock_adjustment" || reference != idempotency_key {
                return Err(AppError::conflict("幂等键已被其他库存调整使用"));
            }
            let balance = load_stock_balance(&mut tx, tenant_id, warehouse_id, product_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(balance);
        }

        let product_active: bool =
            sqlx::query_scalar("SELECT active FROM products WHERE tenant_id=?1 AND id=?2")
                .bind(tenant_id.to_string())
                .bind(product_id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
                .ok_or_else(|| AppError::from(DomainError::not_found("商品不存在")))?;
        if !product_active {
            return Err(AppError::conflict("商品已停用"));
        }
        let warehouse_active: bool =
            sqlx::query_scalar("SELECT active FROM warehouses WHERE tenant_id=?1 AND id=?2")
                .bind(tenant_id.to_string())
                .bind(warehouse_id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
                .ok_or_else(|| AppError::from(DomainError::not_found("仓库不存在")))?;
        if !warehouse_active {
            return Err(AppError::conflict("仓库已停用"));
        }

        let unit = load_inventory_unit(&mut tx, tenant_id, product_id, unit_id).await?;
        let stock_quantity = StockQuantity::new(quantity.abs(), unit.snapshot())?;
        let movement_type = if quantity > Decimal::ZERO {
            MovementType::AdjustmentIn
        } else {
            MovementType::AdjustmentOut
        };
        let result = apply_stock_delta(
            &mut tx,
            tenant_id,
            warehouse_id,
            product_id,
            stock_quantity,
            movement_type,
            "stock_adjustment",
            idempotency_key,
            note,
        )
        .await?;
        let event = DomainEvent::StockAdjusted {
            tenant_id,
            warehouse_id,
            product_id,
            quantity: quantity.to_string(),
            occurred_at: Utc::now(),
        };
        insert_outbox(&mut tx, &event).await?;
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            "stock.adjust",
            "stock_adjustment",
            idempotency_key,
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(StockBalance {
            tenant_id,
            warehouse_id,
            product_id,
            quantity: result.quantity,
            updated_at: result.updated_at,
        })
    }
}

pub(crate) async fn begin_immediate(
    pool: &SqlitePool,
) -> Result<sqlx::Transaction<'_, sqlx::Sqlite>, AppError> {
    pool.begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))
}

#[allow(clippy::too_many_arguments)]
#[derive(Clone, Copy)]
enum LegacyOrderKind {
    Purchase,
    Sales,
}

struct LegacyOrderPosting<'a> {
    kind: LegacyOrderKind,
    order_id: uuid::Uuid,
    order_no: &'a str,
    order_line_id: &'a str,
    request_key: &'a str,
    line_id: Option<&'a str>,
    /// Planned base quantity of the legacy order line; the unified detail
    /// keeps this as its bill quantity so partial receipts accumulate.
    planned_base_quantity: Decimal,
}

#[allow(clippy::too_many_arguments)]
async fn post_legacy_order_line(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    warehouse_id: WarehouseId,
    product_id: ProductId,
    transaction_price: Decimal,
    base_quantity: Decimal,
    context: LegacyOrderPosting<'_>,
) -> Result<(), AppError> {
    use jxc_application::{LedgerDirection, LedgerEntry};
    use jxc_domain::{Price6, Qty4};

    let sku_id: Option<String> = sqlx::query_scalar(
        "SELECT sku_id FROM product_sku_bindings WHERE tenant_id=?1 AND product_id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(product_id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let sku_id = sku_id.ok_or_else(|| {
        AppError::validation(format!(
            "旧商品 {product_id} 尚未绑定默认 SKU，不能切换到新库存账本"
        ))
    })?;
    let sku_uuid = Uuid::parse_str(&sku_id)
        .map_err(|_| AppError::infrastructure("product_sku_bindings 中存在无效 SKU ID"))?;
    let quantity = Qty4::from_decimal(base_quantity)?;
    let unit_price = Price6::from_decimal(transaction_price)?;
    let now = Utc::now();
    // Legacy purchase receipts / sales shipments create unified bills through
    // this helper rather than StockBillRepository::execute. Enforce the same
    // current-period lock here; the outer order operation has already handled
    // idempotent replay before reaching this point.
    let closed_period: Option<String> = sqlx::query_scalar(
        "SELECT period FROM accounting_periods \
         WHERE tenant_id=?1 AND period=substr(?2,1,7) AND status='closed'",
    )
    .bind(tenant_id.to_string())
    .bind(timestamp(now))
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if let Some(period) = closed_period {
        return Err(AppError::conflict(format!(
            "会计期间 {period} 已结账，禁止新增或修改单据，请反结账后重试或联系管理员"
        )));
    }
    let direction = match context.kind {
        LegacyOrderKind::Purchase => LedgerDirection::In,
        LegacyOrderKind::Sales => LedgerDirection::Out,
    };
    let operation = match context.kind {
        LegacyOrderKind::Purchase => "purchase_receipt",
        LegacyOrderKind::Sales => "sales_shipment",
    };
    // Deterministic identities: one unified bill per legacy order and one
    // stable detail per legacy order line, so repeated receipts of the same
    // order accumulate executed quantity and cost on the same rows.
    let bill_id = Uuid::new_v5(&context.order_id, b"legacy-bill");
    let detail_id = Uuid::new_v5(
        &context.order_id,
        format!("legacy-detail:{}", context.order_line_id).as_bytes(),
    );
    let source_line_key = format!(
        "{}:{}:{}",
        context.order_line_id,
        context.request_key,
        context.line_id.unwrap_or("")
    );
    let entry = LedgerEntry {
        tenant_id,
        warehouse_id,
        sku_id: SkuId::from_uuid(sku_uuid),
        batch_no: String::new(),
        expire_date: None,
        direction,
        movement_type: operation.into(),
        quantity,
        unit_cost: unit_price,
        cost_override: None,
        cost_layer_id: None,
        allow_negative_stock: false,
        expired_release: false,
        released_reserved_quantity: Qty4::ZERO,
        reference_type: match context.kind {
            LegacyOrderKind::Purchase => "legacy_purchase_order".into(),
            LegacyOrderKind::Sales => "legacy_sales_order".into(),
        },
        reference_id: context.order_id.to_string(),
        bill_id: Some(StockBillId::from_uuid(bill_id)),
        bill_detail_id: Some(StockBillDetailId::from_uuid(detail_id)),
        source_line_key,
        request_key: context.request_key.into(),
        occurred_at: now,
    };
    let posted = super::super::ledger_sqlite::post_in_transaction(tx, &entry).await?;
    if posted.replayed {
        return Ok(());
    }

    let (bill_type, direction_text) = match context.kind {
        LegacyOrderKind::Purchase => ("purchase_in", "in"),
        LegacyOrderKind::Sales => ("sale_out", "out"),
    };
    sqlx::query(
        "INSERT INTO stock_bills \
         (id,tenant_id,bill_type,bill_no,bill_date,warehouse_id,status,source_doc_no, \
          legacy_order_id,version,created_at,updated_at) \
         VALUES (?1,?2,?3,?4,?5,?6,'executing',?7,?8,0,?9,?9) \
         ON CONFLICT(id) DO NOTHING",
    )
    .bind(bill_id.to_string())
    .bind(tenant_id.to_string())
    .bind(bill_type)
    .bind(format!("LEG-{}", context.order_no))
    .bind(timestamp(now))
    .bind(warehouse_id.to_string())
    .bind(context.order_no)
    .bind(context.order_id.to_string())
    .bind(timestamp(now))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let planned = Qty4::from_decimal(context.planned_base_quantity)?;
    let planned_amount = Money4::from_qty_and_price(planned, unit_price)?;
    let line_no: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(line_no),0)+1 FROM stock_bill_details \
         WHERE tenant_id=?1 AND bill_id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    sqlx::query(
        "INSERT INTO stock_bill_details \
         (id,tenant_id,bill_id,line_no,sku_id,batch_no,qty,executed_qty,unit_price,amount, \
          cost_price,cost_amount,source_detail_id) \
         VALUES (?1,?2,?3,?4,?5,'',?6,0,?7,?8,NULL,NULL,NULL) \
         ON CONFLICT(id) DO NOTHING",
    )
    .bind(detail_id.to_string())
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .bind(line_no)
    .bind(sku_id)
    .bind(planned.raw())
    .bind(unit_price.raw())
    .bind(planned_amount.raw())
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let current = sqlx::query(
        "SELECT executed_qty,COALESCE(cost_amount,0) AS cost_amount \
         FROM stock_bill_details WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(detail_id.to_string())
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let executed = current
        .try_get::<i64, _>("executed_qty")
        .map_err(InfraError::from)?;
    let cost_total = current
        .try_get::<i64, _>("cost_amount")
        .map_err(InfraError::from)?;
    let new_executed = executed
        .checked_add(quantity.raw())
        .ok_or_else(|| AppError::validation("累计执行数量超出定点数范围"))?;
    let new_cost = cost_total
        .checked_add(posted.cost_amount.raw())
        .ok_or_else(|| AppError::validation("累计成本金额超出定点数范围"))?;
    let cost_price =
        Price6::from_amount_and_qty(Money4::from_raw(new_cost), Qty4::from_raw(new_executed))?;
    // Rounding of per-receipt base conversions can slightly exceed the stored
    // planned quantity; widen qty so the executed_qty<=qty check still holds.
    sqlx::query(
        "UPDATE stock_bill_details SET executed_qty=?3,cost_amount=?4,cost_price=?5, \
           qty=CASE WHEN ?3>qty THEN ?3 ELSE qty END \
         WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(detail_id.to_string())
    .bind(new_executed)
    .bind(new_cost)
    .bind(cost_price.raw())
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    sqlx::query(
        "INSERT INTO stock_bill_executions \
         (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount,idempotency_key,executed_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) \
         ON CONFLICT(tenant_id,idempotency_key,bill_detail_id) DO NOTHING",
    )
    .bind(StockFlowId::new().to_string())
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .bind(detail_id.to_string())
    .bind(direction_text)
    .bind(quantity.raw())
    .bind(posted.cost_amount.raw())
    .bind(format!("legacy:{}:{}", context.request_key, context.order_line_id))
    .bind(timestamp(now))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    sqlx::query(
        "UPDATE stock_bills SET version=version+1,updated_at=?3,status= \
           CASE WHEN NOT EXISTS (SELECT 1 FROM stock_bill_details \
             WHERE tenant_id=?1 AND bill_id=?2 AND executed_qty<qty) \
           THEN 'closed' ELSE 'executing' END \
         WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .bind(timestamp(now))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn apply_stock_delta(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    warehouse_id: WarehouseId,
    product_id: ProductId,
    stock_quantity: StockQuantity,
    movement_type: MovementType,
    reference_type: &str,
    reference_id: &str,
    note: Option<String>,
) -> Result<StockDeltaResult, AppError> {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO stock_balances (tenant_id, warehouse_id, product_id, quantity, updated_at) VALUES (?1,?2,?3,'0',?4) ON CONFLICT DO NOTHING",
    )
    .bind(tenant_id.to_string())
    .bind(warehouse_id.to_string())
    .bind(product_id.to_string())
    .bind(timestamp(now))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    let current_row = sqlx::query(
        "SELECT quantity FROM stock_balances WHERE tenant_id=?1 AND warehouse_id=?2 AND product_id=?3",
    )
    .bind(tenant_id.to_string())
    .bind(warehouse_id.to_string())
    .bind(product_id.to_string())
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let current = decimal(&current_row, "quantity")?;
    let delta = match movement_type {
        MovementType::SalesShipment | MovementType::AdjustmentOut => -stock_quantity.base_quantity,
        MovementType::PurchaseReceipt | MovementType::AdjustmentIn => stock_quantity.base_quantity,
    };
    let next = current + delta;
    if next < Decimal::ZERO {
        return Err(DomainError::InsufficientStock {
            available: current.to_string(),
            requested: stock_quantity.base_quantity.to_string(),
        }
        .into());
    }
    let updated_at = Utc::now();
    sqlx::query(
        "UPDATE stock_balances SET quantity=?4, updated_at=?5 WHERE tenant_id=?1 AND warehouse_id=?2 AND product_id=?3",
    )
    .bind(tenant_id.to_string())
    .bind(warehouse_id.to_string())
    .bind(product_id.to_string())
    .bind(next.to_string())
    .bind(timestamp(updated_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let movement = StockMovement::new_with_stock_quantity(
        tenant_id,
        warehouse_id,
        product_id,
        movement_type,
        stock_quantity,
        next,
        reference_type.to_string(),
        reference_id.to_string(),
        note,
    )?;
    sqlx::query(
        "INSERT INTO stock_movements (id, tenant_id, warehouse_id, product_id, movement_type, quantity, input_quantity, unit_id, unit_name_snapshot, unit_factor, balance_after, reference_type, reference_id, note, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
    )
    .bind(movement.id.to_string())
    .bind(tenant_id.to_string())
    .bind(warehouse_id.to_string())
    .bind(product_id.to_string())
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
    Ok(StockDeltaResult {
        quantity: next,
        updated_at,
    })
}

async fn load_inventory_unit(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    product_id: ProductId,
    unit_id: Option<ProductUnitId>,
) -> Result<ProductUnit, AppError> {
    let row = if let Some(unit_id) = unit_id {
        sqlx::query(
            "SELECT id, tenant_id, product_id, name, factor_to_base, is_base, active, created_at, updated_at FROM product_units WHERE tenant_id=?1 AND id=?2 AND product_id=?3",
        )
        .bind(tenant_id.to_string())
        .bind(unit_id.to_string())
        .bind(product_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
    } else {
        sqlx::query(
            "SELECT u.id, u.tenant_id, u.product_id, u.name, u.factor_to_base, u.is_base, u.active, u.created_at, u.updated_at FROM products p JOIN product_units u ON u.tenant_id=p.tenant_id AND u.id=p.base_unit_id WHERE p.tenant_id=?1 AND p.id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
    }
    .ok_or_else(|| AppError::from(DomainError::validation("商品单位不存在、已停用或不属于该商品")))?;
    if !super::support::boolean(&row, "active")? {
        return Err(AppError::from(DomainError::validation("商品单位已停用")));
    }
    Ok(ProductUnit {
        id: uuid(&row, "id")?.into(),
        tenant_id: uuid(&row, "tenant_id")?.into(),
        product_id: uuid(&row, "product_id")?.into(),
        name: text(&row, "name")?,
        factor_to_base: decimal(&row, "factor_to_base")?,
        is_base: super::support::boolean(&row, "is_base")?,
        active: super::support::boolean(&row, "active")?,
        created_at: datetime(&row, "created_at")?,
        updated_at: datetime(&row, "updated_at")?,
    })
}

async fn load_stock_balance(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    warehouse_id: WarehouseId,
    product_id: ProductId,
) -> Result<StockBalance, AppError> {
    let row = sqlx::query(
        "SELECT quantity, updated_at FROM stock_balances WHERE tenant_id=?1 AND warehouse_id=?2 AND product_id=?3",
    )
    .bind(tenant_id.to_string())
    .bind(warehouse_id.to_string())
    .bind(product_id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    match row {
        Some(row) => Ok(StockBalance {
            tenant_id,
            warehouse_id,
            product_id,
            quantity: decimal(&row, "quantity")?,
            updated_at: datetime(&row, "updated_at")?,
        }),
        None => Ok(StockBalance {
            tenant_id,
            warehouse_id,
            product_id,
            quantity: Decimal::ZERO,
            updated_at: Utc::now(),
        }),
    }
}

pub struct SqliteCatalogWriter {
    pool: SqlitePool,
}

impl SqliteCatalogWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl CategoryWritePort for SqliteCatalogWriter {
    async fn create(&self, category: &Category, key: &str) -> Result<Category, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((reference_type, reference)) =
            find_idempotency_reference(&mut tx, category.tenant_id, key, "category.create").await?
        {
            if reference_type != "category" {
                return Err(AppError::conflict("幂等键已被其他对象使用"));
            }
            let categories = load_categories(&mut tx, category.tenant_id, category.kind).await?;
            let existing = categories
                .into_iter()
                .find(|item| item.id.to_string() == reference)
                .ok_or_else(|| AppError::conflict("幂等键已用于其他分类创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        let inserted = reserve_idempotency(
            &mut tx,
            category.tenant_id,
            key,
            "category.create",
            "category",
            &category.id.to_string(),
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(category.clone());
        }
        let mut categories = load_categories(&mut tx, category.tenant_id, category.kind).await?;
        validate_category_parent(&categories, category.kind, category.parent_id)?;
        categories.push(category.clone());
        validate_category_tree(&categories)?;
        let table = category_table(category.kind);
        sqlx::query(AssertSqlSafe(format!(
            "INSERT INTO {table} (id, tenant_id, parent_id, kind, code, name, sort_order, active, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"
        )))
        .bind(category.id.to_string()).bind(category.tenant_id.to_string())
        .bind(category.parent_id.map(|id| id.to_string())).bind(category.kind.as_str())
        .bind(&category.code).bind(&category.name).bind(category.sort_order)
        .bind(i64::from(category.active)).bind(timestamp(category.created_at)).bind(timestamp(category.updated_at))
        .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(category.clone())
    }

    async fn update(&self, category: &Category, key: &str) -> Result<Category, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((operation, reference_type, reference)) =
            find_idempotency_record(&mut tx, category.tenant_id, key).await?
        {
            if operation != "category.update"
                || reference_type != "category"
                || reference != category.id.to_string()
            {
                return Err(AppError::conflict("幂等键已被其他分类操作使用"));
            }
            let categories = load_categories(&mut tx, category.tenant_id, category.kind).await?;
            let existing = categories
                .into_iter()
                .find(|item| item.id == category.id)
                .ok_or_else(|| DomainError::not_found("分类不存在或不属于当前租户"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        let mut categories = load_categories(&mut tx, category.tenant_id, category.kind).await?;
        validate_category_parent(&categories, category.kind, category.parent_id)?;
        let current = categories
            .iter_mut()
            .find(|item| item.id == category.id)
            .ok_or_else(|| DomainError::not_found("分类不存在或不属于当前租户"))?;
        current.update(
            category.parent_id,
            category.name.clone(),
            category.sort_order,
            category.active,
        )?;
        validate_category_tree(&categories)?;
        let category = categories
            .into_iter()
            .find(|item| item.id == category.id)
            .ok_or_else(|| DomainError::not_found("分类不存在或不属于当前租户"))?;
        reserve_idempotency(
            &mut tx,
            category.tenant_id,
            key,
            "category.update",
            "category",
            &category.id.to_string(),
        )
        .await?;
        let table = category_table(category.kind);
        let result = sqlx::query(AssertSqlSafe(format!(
            "UPDATE {table} SET parent_id=?3, name=?4, sort_order=?5, active=?6, updated_at=?7 WHERE tenant_id=?1 AND id=?2"
        )))
        .bind(category.tenant_id.to_string()).bind(category.id.to_string())
        .bind(category.parent_id.map(|id| id.to_string())).bind(&category.name)
        .bind(category.sort_order).bind(i64::from(category.active)).bind(timestamp(category.updated_at))
        .execute(&mut *tx).await.map_err(InfraError::from)?;
        if result.rows_affected() != 1 {
            return Err(DomainError::not_found("分类不存在或不属于当前租户").into());
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(category.clone())
    }

    async fn delete(
        &self,
        tenant_id: TenantId,
        kind: CategoryKind,
        id: CategoryId,
        key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = id.to_string();
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "category.delete",
            "category",
            &reference,
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        let categories = load_categories(&mut tx, tenant_id, kind).await?;
        if !categories.iter().any(|category| category.id == id) {
            return Err(DomainError::not_found("分类不存在或不属于当前租户").into());
        }
        if categories
            .iter()
            .any(|category| category.parent_id == Some(id))
        {
            return Err(DomainError::validation("请先删除或移动子分类").into());
        }
        let owner_table = match kind {
            CategoryKind::Product => "products",
            CategoryKind::Partner => "partners",
            CategoryKind::Warehouse => "warehouses",
        };
        let references: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {owner_table} WHERE tenant_id=?1 AND category_id=?2"
        )))
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let goods_references = if kind == CategoryKind::Product {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM goods WHERE tenant_id=?1 AND category_id=?2",
            )
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(InfraError::from)?
        } else {
            0
        };
        if references + goods_references > 0 {
            return Err(DomainError::validation("分类仍被基础资料引用，不能删除").into());
        }
        let table = category_table(kind);
        let result = sqlx::query(AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE tenant_id=?1 AND id=?2"
        )))
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if result.rows_affected() != 1 {
            return Err(DomainError::not_found("分类不存在或不属于当前租户").into());
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn reorder(
        &self,
        tenant_id: TenantId,
        kind: CategoryKind,
        category_id: CategoryId,
        sibling_id: CategoryId,
        key: &str,
    ) -> Result<Vec<Category>, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = format!("{category_id}:{sibling_id}");
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "category.reorder",
            "category",
            &reference,
        )
        .await?;
        if !inserted {
            let categories = load_categories(&mut tx, tenant_id, kind).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(categories);
        }
        let categories = load_categories(&mut tx, tenant_id, kind).await?;
        let category = categories
            .iter()
            .find(|category| category.id == category_id)
            .ok_or_else(|| DomainError::not_found("分类不存在或不属于当前租户"))?
            .clone();
        let sibling = categories
            .iter()
            .find(|category| category.id == sibling_id)
            .ok_or_else(|| DomainError::not_found("相邻分类不存在或不属于当前租户"))?
            .clone();
        if category.parent_id != sibling.parent_id {
            return Err(DomainError::validation("只能在相同父分类内调整顺序").into());
        }
        let mut siblings: Vec<_> = categories
            .iter()
            .filter(|candidate| candidate.parent_id == category.parent_id)
            .cloned()
            .collect();
        siblings.sort_by(|left, right| {
            left.sort_order
                .cmp(&right.sort_order)
                .then_with(|| left.code.cmp(&right.code))
                .then_with(|| left.id.as_uuid().cmp(&right.id.as_uuid()))
        });
        let left = siblings
            .iter()
            .position(|category| category.id == category_id)
            .ok_or_else(|| DomainError::not_found("分类不存在"))?;
        let right = siblings
            .iter()
            .position(|category| category.id == sibling_id)
            .ok_or_else(|| DomainError::not_found("相邻分类不存在"))?;
        if left.abs_diff(right) != 1 {
            return Err(DomainError::validation("只能与相邻的同级分类交换顺序").into());
        }
        siblings.swap(left, right);
        let table = category_table(kind);
        let now = Utc::now();
        for (index, category) in siblings.into_iter().enumerate() {
            let sort_order = i32::try_from(index * 10)
                .map_err(|_| DomainError::validation("分类排序值超出范围"))?;
            sqlx::query(AssertSqlSafe(format!(
                "UPDATE {table} SET sort_order=?3, updated_at=?4 WHERE tenant_id=?1 AND id=?2"
            )))
            .bind(tenant_id.to_string())
            .bind(category.id.to_string())
            .bind(sort_order)
            .bind(timestamp(now))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        let categories = load_categories(&mut tx, tenant_id, kind).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(categories)
    }
}

async fn load_categories(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    kind: CategoryKind,
) -> Result<Vec<Category>, AppError> {
    let table = category_table(kind);
    let rows = sqlx::query(AssertSqlSafe(format!(
        "SELECT id, tenant_id, parent_id, code, name, sort_order, active, created_at, updated_at FROM {table} WHERE tenant_id=?1 ORDER BY parent_id, sort_order, code, id"
    )))
    .bind(tenant_id.to_string())
    .fetch_all(tx)
    .await
    .map_err(InfraError::from)?;
    rows.iter()
        .map(|row| map_category(row, kind))
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

#[async_trait]
impl ProductUnitWritePort for SqliteCatalogWriter {
    async fn create(&self, unit: &ProductUnit, key: &str) -> Result<ProductUnit, AppError> {
        if unit.is_base {
            return Err(DomainError::validation("基准单位由商品自动创建").into());
        }
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            unit.tenant_id,
            key,
            "product_unit.create",
            "product_unit",
            &unit.id.to_string(),
        )
        .await?;
        if !inserted {
            let (_, _, reference) = find_idempotency_record(&mut tx, unit.tenant_id, key)
                .await?
                .ok_or_else(|| AppError::conflict("幂等记录不存在"))?;
            let row = sqlx::query(
                "SELECT id, tenant_id, product_id, name, factor_to_base, is_base, active, created_at, updated_at FROM product_units WHERE tenant_id=?1 AND id=?2",
            )
            .bind(unit.tenant_id.to_string())
            .bind(reference)
            .fetch_one(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            let existing = super::catalog::map_unit(&row)?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        sqlx::query("INSERT INTO product_units (id, tenant_id, product_id, name, factor_to_base, is_base, active, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,0,?6,?7,?8)")
            .bind(unit.id.to_string()).bind(unit.tenant_id.to_string()).bind(unit.product_id.to_string())
            .bind(&unit.name).bind(unit.factor_to_base.to_string()).bind(i64::from(unit.active))
            .bind(timestamp(unit.created_at)).bind(timestamp(unit.updated_at))
            .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(unit.clone())
    }

    async fn update(&self, unit: &ProductUnit, key: &str) -> Result<ProductUnit, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            unit.tenant_id,
            key,
            "product_unit.update",
            "product_unit",
            &unit.id.to_string(),
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(unit.clone());
        }
        let current = sqlx::query(
            "SELECT is_base, product_id FROM product_units WHERE tenant_id=?1 AND id=?2",
        )
        .bind(unit.tenant_id.to_string())
        .bind(unit.id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| DomainError::not_found("商品单位不存在或不属于当前租户"))?;
        if super::support::boolean(&current, "is_base")? != unit.is_base
            || uuid(&current, "product_id")? != unit.product_id.as_uuid()
        {
            return Err(DomainError::validation("基准单位和单位所属商品不可变更").into());
        }
        let result = sqlx::query("UPDATE product_units SET name=?3, factor_to_base=?4, active=?5, updated_at=?6 WHERE tenant_id=?1 AND id=?2")
            .bind(unit.tenant_id.to_string()).bind(unit.id.to_string()).bind(&unit.name)
            .bind(unit.factor_to_base.to_string()).bind(i64::from(unit.active)).bind(timestamp(unit.updated_at))
            .execute(&mut *tx).await.map_err(InfraError::from)?;
        if result.rows_affected() != 1 {
            return Err(DomainError::not_found("商品单位不存在或不属于当前租户").into());
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(unit.clone())
    }
}

async fn append_rename_alias(tx: &mut SqliteConnection, alias: &Alias) -> Result<(), AppError> {
    let table = naming_tables(alias.owner_kind);
    let (goods_column, goods_value) = if alias.owner_kind == NameOwnerKind::Product {
        (
            ", goods_id",
            ", (SELECT s.goods_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=?2 AND b.product_id=?3)",
        )
    } else {
        ("", "")
    };
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO {table} (id, tenant_id, owner_id, alias_type, name, sort_order, source, active, historical_changed_at, changed_by, reason, created_at, updated_at{goods_column}) SELECT ?1,?2,?3,'name',?4,COALESCE(MAX(sort_order),0)+1,'rename',1,?5,?6,?7,?5,?5{goods_value} FROM {table} WHERE tenant_id=?2 AND owner_id=?3 AND alias_type='name'"
    )))
    .bind(alias.id.to_string())
    .bind(alias.tenant_id.to_string())
    .bind(alias.owner_id.to_string())
    .bind(&alias.name)
    .bind(alias.historical_changed_at.map(timestamp))
    .bind(alias.changed_by.map(|id| id.to_string()))
    .bind(&alias.reason)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    link_product_alias_goods(tx, alias).await?;
    Ok(())
}

async fn link_product_alias_goods(
    tx: &mut SqliteConnection,
    alias: &Alias,
) -> Result<(), AppError> {
    if alias.owner_kind != NameOwnerKind::Product {
        return Ok(());
    }
    sqlx::query(
        "UPDATE product_aliases SET goods_id=(\
             SELECT s.goods_id FROM product_sku_bindings b \
             JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
             WHERE b.tenant_id=?1 AND b.product_id=?2\
         ) WHERE tenant_id=?1 AND id=?3 AND source='manual'",
    )
    .bind(alias.tenant_id.to_string())
    .bind(alias.owner_id.to_string())
    .bind(alias.id.to_string())
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn load_alias(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    kind: NameOwnerKind,
    id: AliasId,
) -> Result<Option<Alias>, AppError> {
    let table = naming_tables(kind);
    let goods_column = naming_goods_column(kind, "");
    let row = sqlx::query(AssertSqlSafe(format!(
        "SELECT id, tenant_id, owner_id, {goods_column}, alias_type, name, sort_order, source, active, historical_changed_at, changed_by, reason, created_at, updated_at FROM {table} WHERE tenant_id=?1 AND id=?2"
    )))
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(tx)
    .await
    .map_err(InfraError::from)?;
    Ok(row
        .as_ref()
        .map(|row| map_alias(row, kind).map_err(DomainError::from))
        .transpose()?)
}

async fn load_barcode(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: ProductBarcodeId,
) -> Result<Option<ProductBarcode>, AppError> {
    let row = sqlx::query(
        "SELECT id, tenant_id, product_id, sku_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at FROM product_barcodes WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(tx)
    .await
    .map_err(InfraError::from)?;
    row.as_ref()
        .map(|row| map_barcode(row).map_err(AppError::from))
        .transpose()
}

async fn load_primary_barcode_for_audit(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    product_id: ProductId,
    excluded_id: Option<ProductBarcodeId>,
) -> Result<Option<ProductBarcode>, AppError> {
    let row = sqlx::query(
        "SELECT id FROM product_barcodes \
         WHERE tenant_id=?1 AND product_id=?2 AND is_primary=1 \
           AND (?3 IS NULL OR id<>?3) LIMIT 1",
    )
    .bind(tenant_id.to_string())
    .bind(product_id.to_string())
    .bind(excluded_id.map(|id| id.to_string()))
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let id = Uuid::parse_str(&text(&row, "id")?)
        .map_err(|error| AppError::infrastructure(format!("条码 ID 无效: {error}")))?;
    load_barcode(tx, tenant_id, ProductBarcodeId::from(id)).await
}

async fn append_retired_primary_barcode_audit(
    tx: &mut SqliteConnection,
    previous_primary: Option<&ProductBarcode>,
    actor: UserId,
    key: &str,
    created_at: DateTime<Utc>,
) -> Result<(), AppError> {
    let Some(previous) = previous_primary else {
        return Ok(());
    };
    let mut current = previous.clone();
    current.is_primary = false;
    append_snapshot_audit(
        tx,
        Some(previous),
        Some(&current),
        previous.tenant_id,
        actor,
        MasterDataAuditOperation::Update,
        MasterDataAuditTargetType::ProductBarcode,
        previous.id.as_uuid(),
        key,
        created_at,
        &["created_at", "updated_at"],
    )
    .await?;
    Ok(())
}

async fn ensure_product_in_tenant(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    product_id: ProductId,
) -> Result<(), AppError> {
    let exists: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(product_id.to_string())
            .fetch_one(tx)
            .await
            .map_err(InfraError::from)?;
    if exists == 0 {
        return Err(jxc_domain::DomainError::not_found("商品不存在或不属于当前租户").into());
    }
    Ok(())
}

#[async_trait]
impl ProductBarcodeWritePort for SqliteCatalogWriter {
    async fn create_barcode(
        &self,
        barcode: &ProductBarcode,
        actor: UserId,
        key: &str,
    ) -> Result<ProductBarcode, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            barcode.tenant_id,
            key,
            "barcode.create",
            "product_barcode",
            &barcode.id.to_string(),
        )
        .await?;
        if !inserted {
            let existing = load_barcode(&mut tx, barcode.tenant_id, barcode.id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他条码创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        ensure_product_in_tenant(&mut tx, barcode.tenant_id, barcode.product_id).await?;
        let previous_primary = if barcode.is_primary {
            load_primary_barcode_for_audit(&mut tx, barcode.tenant_id, barcode.product_id, None)
                .await?
        } else {
            None
        };
        if barcode.is_primary {
            sqlx::query(
                "UPDATE product_barcodes SET is_primary=0, updated_at=?3 WHERE tenant_id=?1 AND product_id=?2 AND is_primary=1",
            )
            .bind(barcode.tenant_id.to_string())
            .bind(barcode.product_id.to_string())
            .bind(timestamp(Utc::now()))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        sqlx::query(
            "INSERT INTO product_barcodes (id, tenant_id, product_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at, sku_id) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,\
               COALESCE(?12,(SELECT b.sku_id FROM product_sku_bindings b WHERE b.tenant_id=?2 AND b.product_id=?3)))",
        )
        .bind(barcode.id.to_string())
        .bind(barcode.tenant_id.to_string())
        .bind(barcode.product_id.to_string())
        .bind(barcode.code_type.as_str())
        .bind(&barcode.code_value)
        .bind(i64::from(barcode.is_primary))
        .bind(i64::from(barcode.active))
        .bind(barcode.valid_from.map(|date| date.to_string()))
        .bind(barcode.valid_to.map(|date| date.to_string()))
        .bind(timestamp(barcode.created_at))
        .bind(timestamp(barcode.updated_at))
        .bind(barcode.sku_id.map(|id| id.to_string()))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if let Some(previous_primary) = previous_primary.as_ref()
            && previous_primary.id != barcode.id
        {
            append_retired_primary_barcode_audit(
                &mut tx,
                Some(previous_primary),
                actor,
                key,
                barcode.updated_at,
            )
            .await?;
        }
        let saved = load_barcode(&mut tx, barcode.tenant_id, barcode.id)
            .await?
            .unwrap_or_else(|| barcode.clone());
        append_snapshot_audit(
            &mut tx,
            None,
            Some(&saved),
            barcode.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::ProductBarcode,
            barcode.id.as_uuid(),
            key,
            barcode.created_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn update_barcode(
        &self,
        barcode: &ProductBarcode,
        actor: UserId,
        key: &str,
    ) -> Result<ProductBarcode, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            barcode.tenant_id,
            key,
            "barcode.update",
            "product_barcode",
            &barcode.id.to_string(),
        )
        .await?;
        if !inserted {
            let existing = load_barcode(&mut tx, barcode.tenant_id, barcode.id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他条码更新请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        let current = load_barcode(&mut tx, barcode.tenant_id, barcode.id)
            .await?
            .ok_or_else(|| jxc_domain::DomainError::not_found("条码不存在或不属于当前租户"))?;
        if current.product_id != barcode.product_id {
            return Err(jxc_domain::DomainError::validation("条码不属于该商品").into());
        }
        ensure_product_in_tenant(&mut tx, barcode.tenant_id, barcode.product_id).await?;
        let previous_primary = if barcode.is_primary {
            load_primary_barcode_for_audit(
                &mut tx,
                barcode.tenant_id,
                barcode.product_id,
                Some(barcode.id),
            )
            .await?
        } else {
            None
        };
        if barcode.is_primary {
            sqlx::query(
                "UPDATE product_barcodes SET is_primary=0, updated_at=?4 WHERE tenant_id=?1 AND product_id=?2 AND id<>?3 AND is_primary=1",
            )
            .bind(barcode.tenant_id.to_string())
            .bind(barcode.product_id.to_string())
            .bind(barcode.id.to_string())
            .bind(timestamp(Utc::now()))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        let result = sqlx::query(
            "UPDATE product_barcodes SET code_type=?3, code_value=?4, is_primary=?5, active=?6, valid_from=?7, valid_to=?8, updated_at=?9 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(barcode.tenant_id.to_string())
        .bind(barcode.id.to_string())
        .bind(barcode.code_type.as_str())
        .bind(&barcode.code_value)
        .bind(i64::from(barcode.is_primary))
        .bind(i64::from(barcode.active))
        .bind(barcode.valid_from.map(|date| date.to_string()))
        .bind(barcode.valid_to.map(|date| date.to_string()))
        .bind(timestamp(barcode.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(jxc_domain::DomainError::not_found("条码不存在或不属于当前租户").into());
        }
        append_retired_primary_barcode_audit(
            &mut tx,
            previous_primary.as_ref(),
            actor,
            key,
            barcode.updated_at,
        )
        .await?;
        let saved = load_barcode(&mut tx, barcode.tenant_id, barcode.id)
            .await?
            .unwrap_or_else(|| barcode.clone());
        append_snapshot_audit(
            &mut tx,
            Some(&current),
            Some(&saved),
            barcode.tenant_id,
            actor,
            if current.active && !saved.active {
                MasterDataAuditOperation::Deactivate
            } else if !current.active && saved.active {
                MasterDataAuditOperation::Activate
            } else {
                MasterDataAuditOperation::Update
            },
            MasterDataAuditTargetType::ProductBarcode,
            barcode.id.as_uuid(),
            key,
            barcode.updated_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn delete_barcode(
        &self,
        tenant_id: TenantId,
        barcode_id: ProductBarcodeId,
        actor: UserId,
        key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "barcode.delete",
            "product_barcode",
            &barcode_id.to_string(),
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        let previous = load_barcode(&mut tx, tenant_id, barcode_id)
            .await?
            .ok_or_else(|| DomainError::not_found("条码不存在或不属于当前租户"))?;
        let result = sqlx::query("DELETE FROM product_barcodes WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(barcode_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(jxc_domain::DomainError::not_found("条码不存在或不属于当前租户").into());
        }
        append_snapshot_audit(
            &mut tx,
            Some(&previous),
            None,
            tenant_id,
            actor,
            MasterDataAuditOperation::Delete,
            MasterDataAuditTargetType::ProductBarcode,
            barcode_id.as_uuid(),
            key,
            Utc::now(),
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn import_barcodes(
        &self,
        tenant_id: TenantId,
        barcodes: &[ProductBarcode],
        actor: UserId,
        key: &str,
    ) -> Result<bool, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "barcode.import",
            "product_barcode",
            "batch",
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(false);
        }
        let mut previous_by_id: BTreeMap<Uuid, Option<ProductBarcode>> = BTreeMap::new();
        for barcode in barcodes {
            ensure_product_in_tenant(&mut tx, tenant_id, barcode.product_id).await?;
            let barcode_uuid = barcode.id.as_uuid();
            if let std::collections::btree_map::Entry::Vacant(e) =
                previous_by_id.entry(barcode_uuid)
            {
                let previous = load_barcode(&mut tx, tenant_id, barcode.id).await?;
                e.insert(previous);
            }
            if barcode.is_primary {
                if let Some(previous_primary) = load_primary_barcode_for_audit(
                    &mut tx,
                    tenant_id,
                    barcode.product_id,
                    Some(barcode.id),
                )
                .await?
                {
                    previous_by_id
                        .entry(previous_primary.id.as_uuid())
                        .or_insert(Some(previous_primary));
                }
                sqlx::query(
                    "UPDATE product_barcodes SET is_primary=0, updated_at=?4 WHERE tenant_id=?1 AND product_id=?2 AND id<>?3 AND is_primary=1",
                )
                .bind(tenant_id.to_string())
                .bind(barcode.product_id.to_string())
                .bind(barcode.id.to_string())
                .bind(timestamp(Utc::now()))
                .execute(&mut *tx)
                .await
                .map_err(InfraError::from)?;
            }
            sqlx::query(
                "INSERT INTO product_barcodes (id, tenant_id, product_id, code_type, code_value, is_primary, active, valid_from, valid_to, created_at, updated_at, sku_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11, COALESCE(?12,(SELECT b.sku_id FROM product_sku_bindings b WHERE b.tenant_id=?2 AND b.product_id=?3))) ON CONFLICT (id) DO UPDATE SET product_id=excluded.product_id, code_type=excluded.code_type, code_value=excluded.code_value, is_primary=excluded.is_primary, active=excluded.active, valid_from=excluded.valid_from, valid_to=excluded.valid_to, updated_at=excluded.updated_at, sku_id=excluded.sku_id",
            )
            .bind(barcode.id.to_string())
            .bind(tenant_id.to_string())
            .bind(barcode.product_id.to_string())
            .bind(barcode.code_type.as_str())
            .bind(&barcode.code_value)
            .bind(i64::from(barcode.is_primary))
            .bind(i64::from(barcode.active))
            .bind(barcode.valid_from.map(|date| date.to_string()))
            .bind(barcode.valid_to.map(|date| date.to_string()))
            .bind(timestamp(barcode.created_at))
            .bind(timestamp(barcode.updated_at))
            .bind(barcode.sku_id.map(|id| id.to_string()))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        for (barcode_id, previous) in previous_by_id {
            let saved = load_barcode(&mut tx, tenant_id, barcode_id.into())
                .await?
                .ok_or_else(|| AppError::conflict("条码导入后无法读取"))?;
            let operation = match &previous {
                None => MasterDataAuditOperation::Create,
                Some(before) if before.active && !saved.active => {
                    MasterDataAuditOperation::Deactivate
                }
                Some(before) if !before.active && saved.active => {
                    MasterDataAuditOperation::Activate
                }
                Some(_) => MasterDataAuditOperation::Update,
            };
            append_snapshot_audit(
                &mut tx,
                previous.as_ref(),
                Some(&saved),
                tenant_id,
                actor,
                operation,
                MasterDataAuditTargetType::ProductBarcode,
                barcode_id,
                key,
                saved.updated_at,
                &["created_at", "updated_at"],
            )
            .await?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(true)
    }
}

#[async_trait]
impl NamingWritePort for SqliteCatalogWriter {
    async fn create_alias(
        &self,
        alias: &Alias,
        actor: UserId,
        key: &str,
    ) -> Result<Alias, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            alias.tenant_id,
            key,
            "alias.create",
            "alias",
            &alias.id.to_string(),
        )
        .await?;
        if !inserted {
            let alias = load_alias(&mut tx, alias.tenant_id, alias.owner_kind, alias.id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他别名创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(alias);
        }
        let table = naming_tables(alias.owner_kind);
        let sort_order: i32 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT COALESCE(MAX(sort_order),0)+1 FROM {table} WHERE tenant_id=?1 AND owner_id=?2 AND alias_type=?3"
        )))
        .bind(alias.tenant_id.to_string())
        .bind(alias.owner_id.to_string())
        .bind(alias.alias_type.as_str())
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let mut alias = alias.clone();
        alias.assign_sort_order(sort_order)?;
        sqlx::query(AssertSqlSafe(format!(
            "INSERT INTO {table} (id, tenant_id, owner_id, alias_type, name, sort_order, source, active, historical_changed_at, changed_by, reason, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,'manual',?7,?8,?9,?10,?11,?12)"
        )))
        .bind(alias.id.to_string())
        .bind(alias.tenant_id.to_string())
        .bind(alias.owner_id.to_string())
        .bind(alias.alias_type.as_str())
        .bind(&alias.name)
        .bind(alias.sort_order)
        .bind(i64::from(alias.active))
        .bind(alias.historical_changed_at.map(timestamp))
        .bind(alias.changed_by.map(|id| id.to_string()))
        .bind(&alias.reason)
        .bind(timestamp(alias.created_at))
        .bind(timestamp(alias.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        link_product_alias_goods(&mut tx, &alias).await?;
        if alias.owner_kind == NameOwnerKind::Product {
            let saved = load_alias(&mut tx, alias.tenant_id, alias.owner_kind, alias.id)
                .await?
                .unwrap_or_else(|| alias.clone());
            append_snapshot_audit(
                &mut tx,
                None,
                Some(&saved),
                alias.tenant_id,
                actor,
                MasterDataAuditOperation::Create,
                MasterDataAuditTargetType::ProductAlias,
                alias.id.as_uuid(),
                key,
                alias.created_at,
                &[
                    "created_at",
                    "updated_at",
                    "historical_changed_at",
                    "changed_by",
                ],
            )
            .await?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(alias)
    }

    async fn update_alias(
        &self,
        alias: &Alias,
        actor: UserId,
        key: &str,
    ) -> Result<Alias, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            alias.tenant_id,
            key,
            "alias.update",
            "alias",
            &alias.id.to_string(),
        )
        .await?;
        if !inserted {
            let alias = load_alias(&mut tx, alias.tenant_id, alias.owner_kind, alias.id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他别名更新请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(alias);
        }
        let table = naming_tables(alias.owner_kind);
        let current = load_alias(&mut tx, alias.tenant_id, alias.owner_kind, alias.id)
            .await?
            .ok_or_else(|| DomainError::not_found("别名不存在或不属于当前资料"))?;
        if current.source == AliasSource::Rename || current.owner_id != alias.owner_id {
            return Err(DomainError::validation("历史名称别名只读，不能修改或删除").into());
        }
        if current.alias_type != alias.alias_type {
            return Err(DomainError::validation("别名类型不能修改").into());
        }
        if alias.sort_order <= 0 {
            return Err(DomainError::validation("别名顺序号必须大于 0").into());
        }
        if alias.sort_order != current.sort_order {
            let occupant_source: Option<String> = sqlx::query_scalar(AssertSqlSafe(format!(
                "SELECT source FROM {table} WHERE tenant_id=?1 AND owner_id=?2 AND alias_type=?3 AND sort_order=?4 AND id<>?5"
            )))
            .bind(alias.tenant_id.to_string())
            .bind(alias.owner_id.to_string())
            .bind(alias.alias_type.as_str())
            .bind(alias.sort_order)
            .bind(alias.id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            if occupant_source.is_some() {
                if occupant_source.as_deref() != Some("manual") {
                    return Err(AppError::conflict("目标顺序号已被历史名称占用"));
                }
                sqlx::query(AssertSqlSafe(format!(
                    "UPDATE {table} SET sort_order=?6, updated_at=STRFTIME('%Y-%m-%dT%H:%M:%fZ','now') WHERE tenant_id=?1 AND owner_id=?2 AND alias_type=?3 AND sort_order=?4 AND id<>?5"
                )))
                .bind(alias.tenant_id.to_string())
                .bind(alias.owner_id.to_string())
                .bind(alias.alias_type.as_str())
                .bind(alias.sort_order)
                .bind(alias.id.to_string())
                .bind(current.sort_order)
                .execute(&mut *tx)
                .await
                .map_err(InfraError::from)?;
            }
        }
        let result = sqlx::query(AssertSqlSafe(format!(
            "UPDATE {table} SET name=?3, active=?4, sort_order=?5, updated_at=?6 WHERE tenant_id=?1 AND id=?2 AND owner_id=?7 AND source='manual'"
        )))
        .bind(alias.tenant_id.to_string())
        .bind(alias.id.to_string())
        .bind(&alias.name)
        .bind(i64::from(alias.active))
        .bind(alias.sort_order)
        .bind(timestamp(alias.updated_at))
        .bind(alias.owner_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if result.rows_affected() != 1 {
            return Err(DomainError::not_found("别名不存在或不属于当前资料").into());
        }
        if !alias.active {
            sqlx::query("DELETE FROM name_display_preferences WHERE tenant_id=?1 AND alias_id=?2")
                .bind(alias.tenant_id.to_string())
                .bind(alias.id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(InfraError::from)?;
        }
        if alias.owner_kind == NameOwnerKind::Product {
            let saved = load_alias(&mut tx, alias.tenant_id, alias.owner_kind, alias.id)
                .await?
                .unwrap_or_else(|| alias.clone());
            append_snapshot_audit(
                &mut tx,
                Some(&current),
                Some(&saved),
                alias.tenant_id,
                actor,
                if current.active && !saved.active {
                    MasterDataAuditOperation::Deactivate
                } else if !current.active && saved.active {
                    MasterDataAuditOperation::Activate
                } else {
                    MasterDataAuditOperation::Update
                },
                MasterDataAuditTargetType::ProductAlias,
                alias.id.as_uuid(),
                key,
                alias.updated_at,
                &[
                    "created_at",
                    "updated_at",
                    "historical_changed_at",
                    "changed_by",
                ],
            )
            .await?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(alias.clone())
    }

    async fn delete_alias(
        &self,
        tenant_id: TenantId,
        id: AliasId,
        actor: UserId,
        key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "alias.delete",
            "alias",
            &id.to_string(),
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        let mut deleted = false;
        let mut deleted_product_alias = None;
        for kind in [
            NameOwnerKind::Product,
            NameOwnerKind::Partner,
            NameOwnerKind::Warehouse,
        ] {
            let previous = load_alias(&mut tx, tenant_id, kind, id).await?;
            let table = naming_tables(kind);
            let result = sqlx::query(AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE tenant_id=?1 AND id=?2 AND source='manual'"
            )))
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            if result.rows_affected() == 1 {
                deleted = true;
                if kind == NameOwnerKind::Product {
                    deleted_product_alias = previous;
                }
                break;
            }
        }
        if !deleted {
            return Err(DomainError::validation("别名不存在或历史名称别名只读").into());
        }
        sqlx::query("DELETE FROM name_display_preferences WHERE tenant_id=?1 AND alias_id=?2")
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        if let Some(previous) = deleted_product_alias {
            append_snapshot_audit(
                &mut tx,
                Some(&previous),
                None,
                tenant_id,
                actor,
                MasterDataAuditOperation::Delete,
                MasterDataAuditTargetType::ProductAlias,
                id.as_uuid(),
                key,
                Utc::now(),
                &[
                    "created_at",
                    "updated_at",
                    "historical_changed_at",
                    "changed_by",
                ],
            )
            .await?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn set_display_alias(
        &self,
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: Uuid,
        alias_id: Option<AliasId>,
        key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = format!("{}:{owner_id}", owner_kind.as_str());
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "alias.display",
            "name_display",
            &reference,
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        if let Some(alias_id) = alias_id {
            let alias = load_alias(&mut tx, tenant_id, owner_kind, alias_id)
                .await?
                .ok_or_else(|| DomainError::not_found("别名不存在或不属于当前租户"))?;
            if alias.owner_id != owner_id || !alias.active {
                return Err(DomainError::validation("别名不属于该资料或已停用").into());
            }
            if alias.alias_type != AliasType::Name {
                return Err(DomainError::validation("编码别名不能作为对外展示名称").into());
            }
            sqlx::query(
                "INSERT INTO name_display_preferences (tenant_id, owner_kind, owner_id, alias_id, updated_at) VALUES (?1,?2,?3,?4,STRFTIME('%Y-%m-%dT%H:%M:%fZ','now')) ON CONFLICT (tenant_id, owner_kind, owner_id) DO UPDATE SET alias_id=excluded.alias_id, updated_at=excluded.updated_at",
            )
            .bind(tenant_id.to_string())
            .bind(owner_kind.as_str())
            .bind(owner_id.to_string())
            .bind(alias_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        } else {
            sqlx::query(
                "DELETE FROM name_display_preferences WHERE tenant_id=?1 AND owner_kind=?2 AND owner_id=?3",
            )
            .bind(tenant_id.to_string())
            .bind(owner_kind.as_str())
            .bind(owner_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }
}

#[async_trait]
impl ProductPartnerLinkWritePort for SqliteCatalogWriter {
    async fn create(
        &self,
        link: &ProductPartnerLink,
        actor: UserId,
        key: &str,
    ) -> Result<ProductPartnerLink, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            link.tenant_id,
            key,
            "product_partner_link.create",
            "product_partner_link",
            &link.id.to_string(),
        )
        .await?;
        if !inserted {
            let (_, reference_id) = find_idempotency_reference(
                &mut tx,
                link.tenant_id,
                key,
                "product_partner_link.create",
            )
            .await?
            .ok_or_else(|| AppError::conflict("幂等记录不存在"))?;
            let id = Uuid::parse_str(&reference_id)
                .map_err(|_| AppError::conflict("幂等记录的引用 ID 无效"))?;
            let saved = load_product_partner_link(&mut tx, link.tenant_id, id.into())
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他往来单位商品创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(saved);
        }
        sqlx::query("INSERT INTO product_partner_links (id, tenant_id, product_id, partner_id, partner_role, product_name, product_code, active, created_at, updated_at, goods_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,(SELECT s.goods_id FROM product_sku_bindings b JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id WHERE b.tenant_id=?2 AND b.product_id=?3))")
            .bind(link.id.to_string()).bind(link.tenant_id.to_string()).bind(link.product_id.to_string())
            .bind(link.partner_id.map(|id| id.to_string())).bind(link.partner_role.as_str()).bind(&link.product_name)
            .bind(&link.product_code).bind(i64::from(link.active)).bind(timestamp(link.created_at)).bind(timestamp(link.updated_at))
            .execute(&mut *tx).await.map_err(InfraError::from)?;
        let saved = load_product_partner_link(&mut tx, link.tenant_id, link.id)
            .await?
            .ok_or_else(|| AppError::conflict("往来单位商品写入后无法读取"))?;
        append_snapshot_audit(
            &mut tx,
            None,
            Some(&saved),
            link.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::ProductPartnerLink,
            link.id.as_uuid(),
            key,
            link.created_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn update(
        &self,
        link: &ProductPartnerLink,
        actor: UserId,
        key: &str,
    ) -> Result<ProductPartnerLink, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            link.tenant_id,
            key,
            "product_partner_link.update",
            "product_partner_link",
            &link.id.to_string(),
        )
        .await?;
        if !inserted {
            let existing = load_product_partner_link(&mut tx, link.tenant_id, link.id)
                .await?
                .ok_or_else(|| DomainError::not_found("商品关系不存在或不属于当前租户"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        let previous = load_product_partner_link(&mut tx, link.tenant_id, link.id)
            .await?
            .ok_or_else(|| DomainError::not_found("商品关系不存在或不属于当前租户"))?;
        let result = sqlx::query("UPDATE product_partner_links SET product_name=?3, product_code=?4, active=?5, updated_at=?6 WHERE tenant_id=?1 AND id=?2")
            .bind(link.tenant_id.to_string()).bind(link.id.to_string()).bind(&link.product_name)
            .bind(&link.product_code).bind(i64::from(link.active)).bind(timestamp(link.updated_at))
            .execute(&mut *tx).await.map_err(InfraError::from)?;
        if result.rows_affected() != 1 {
            return Err(DomainError::not_found("商品关系不存在或不属于当前租户").into());
        }
        let saved = load_product_partner_link(&mut tx, link.tenant_id, link.id)
            .await?
            .unwrap_or(previous.clone());
        append_snapshot_audit(
            &mut tx,
            Some(&previous),
            Some(&saved),
            link.tenant_id,
            actor,
            if previous.active && !saved.active {
                MasterDataAuditOperation::Deactivate
            } else if !previous.active && saved.active {
                MasterDataAuditOperation::Activate
            } else {
                MasterDataAuditOperation::Update
            },
            MasterDataAuditTargetType::ProductPartnerLink,
            link.id.as_uuid(),
            key,
            link.updated_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn delete(
        &self,
        tenant_id: TenantId,
        id: ProductPartnerLinkId,
        actor: UserId,
        key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "product_partner_link.delete",
            "product_partner_link",
            &id.to_string(),
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        let previous = load_product_partner_link(&mut tx, tenant_id, id)
            .await?
            .ok_or_else(|| DomainError::not_found("商品关系不存在或不属于当前租户"))?;
        let result = sqlx::query("DELETE FROM product_partner_links WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        if result.rows_affected() != 1 {
            return Err(DomainError::not_found("商品关系不存在或不属于当前租户").into());
        }
        append_snapshot_audit(
            &mut tx,
            Some(&previous),
            None,
            tenant_id,
            actor,
            MasterDataAuditOperation::Delete,
            MasterDataAuditTargetType::ProductPartnerLink,
            id.as_uuid(),
            key,
            Utc::now(),
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }
}

async fn load_product_partner_link(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: ProductPartnerLinkId,
) -> Result<Option<ProductPartnerLink>, InfraError> {
    let row = sqlx::query(
        "SELECT id, tenant_id, product_id, goods_id, partner_id, partner_role, product_name, product_code, active, created_at, updated_at FROM product_partner_links WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(&mut *tx)
    .await?;
    row.as_ref().map(map_link).transpose()
}

pub(crate) async fn reserve_idempotency(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    key: &str,
    operation: &str,
    reference_type: &str,
    reference_id: &str,
) -> Result<bool, AppError> {
    let result = sqlx::query(
        "INSERT INTO idempotency_records (id, tenant_id, idempotency_key, operation, reference_type, reference_id) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT DO NOTHING",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(tenant_id.to_string())
    .bind(key)
    .bind(operation)
    .bind(reference_type)
    .bind(reference_id)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if result.rows_affected() > 0 {
        return Ok(true);
    }
    let row = sqlx::query(
        "SELECT operation, reference_type, reference_id FROM idempotency_records WHERE tenant_id=?1 AND idempotency_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(key)
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let existing = (
        text(&row, "operation")?,
        text(&row, "reference_type")?,
        text(&row, "reference_id")?,
    );
    let same_operation = existing.0 == operation && existing.1 == reference_type;
    let same_reference = existing.2 == reference_id;
    if same_operation
        && (same_reference
            || operation.ends_with(".create")
            || operation == "product.create_shared")
    {
        Ok(false)
    } else {
        Err(DomainError::conflict("幂等键已用于其他操作或对象").into())
    }
}

async fn find_idempotency_record(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    key: &str,
) -> Result<Option<(String, String, String)>, AppError> {
    let row = sqlx::query(
        "SELECT operation, reference_type, reference_id FROM idempotency_records WHERE tenant_id=?1 AND idempotency_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    row.map(|row| {
        Ok((
            text(&row, "operation")?,
            text(&row, "reference_type")?,
            text(&row, "reference_id")?,
        ))
    })
    .transpose()
}

async fn find_idempotency_reference(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    key: &str,
    expected_operation: &str,
) -> Result<Option<(String, String)>, AppError> {
    let Some((operation, reference_type, reference_id)) =
        find_idempotency_record(tx, tenant_id, key).await?
    else {
        return Ok(None);
    };
    if operation != expected_operation {
        return Err(DomainError::conflict("幂等键已被其他操作使用").into());
    }
    Ok(Some((reference_type, reference_id)))
}

async fn insert_outbox(tx: &mut SqliteConnection, event: &DomainEvent) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO outbox_events (id, tenant_id, event_name, payload) VALUES (?1,?2,?3,?4)",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(event.tenant_id().to_string())
    .bind(event.event_name())
    .bind(serde_json::to_string(event).map_err(InfraError::message)?)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn insert_purchase_order(
    tx: &mut SqliteConnection,
    order: &PurchaseOrder,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO purchase_orders (id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
    )
    .bind(order.id.to_string())
    .bind(order.tenant_id.to_string())
    .bind(&order.order_no)
    .bind(order.supplier_id.to_string())
    .bind(order.warehouse_id.to_string())
    .bind(order.status.as_str())
    .bind(order.total_amount.to_string())
    .bind(timestamp(order.created_at))
    .bind(timestamp(order.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn update_purchase_order(
    tx: &mut SqliteConnection,
    order: &PurchaseOrder,
) -> Result<(), AppError> {
    let result = sqlx::query(
        "UPDATE purchase_orders SET status=?3, total_amount=?4, updated_at=?5, close_reason=?6, closed_at=?7, closed_by=?8 WHERE tenant_id=?1 AND id=?2",
    )
    .bind(order.tenant_id.to_string())
    .bind(order.id.to_string())
    .bind(order.status.as_str())
    .bind(order.total_amount.to_string())
    .bind(timestamp(order.updated_at))
    .bind(&order.close_reason)
    .bind(order.closed_at.map(timestamp))
    .bind(order.closed_by.map(|id| id.to_string()))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if result.rows_affected() == 0 {
        return Err(DomainError::not_found("采购单不存在").into());
    }
    Ok(())
}

async fn insert_sales_order(tx: &mut SqliteConnection, order: &SalesOrder) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO sales_orders (id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
    )
    .bind(order.id.to_string())
    .bind(order.tenant_id.to_string())
    .bind(&order.order_no)
    .bind(order.customer_id.to_string())
    .bind(order.warehouse_id.to_string())
    .bind(order.status.as_str())
    .bind(order.total_amount.to_string())
    .bind(timestamp(order.created_at))
    .bind(timestamp(order.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn update_sales_order(tx: &mut SqliteConnection, order: &SalesOrder) -> Result<(), AppError> {
    let result = sqlx::query(
        "UPDATE sales_orders SET status=?3, total_amount=?4, updated_at=?5 WHERE tenant_id=?1 AND id=?2",
    )
    .bind(order.tenant_id.to_string())
    .bind(order.id.to_string())
    .bind(order.status.as_str())
    .bind(order.total_amount.to_string())
    .bind(timestamp(order.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if result.rows_affected() == 0 {
        return Err(DomainError::not_found("销售单不存在").into());
    }
    Ok(())
}

async fn load_purchase_order_row(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: PurchaseOrderId,
) -> Result<Option<sqlx::sqlite::SqliteRow>, AppError> {
    sqlx::query(
        "SELECT id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, close_reason, closed_at, closed_by, created_at, updated_at FROM purchase_orders WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| AppError::infrastructure(error.to_string()))
}

async fn load_sales_order_row(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: SalesOrderId,
) -> Result<Option<sqlx::sqlite::SqliteRow>, AppError> {
    sqlx::query(
        "SELECT id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, created_at, updated_at FROM sales_orders WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| AppError::infrastructure(error.to_string()))
}

async fn load_purchase_order(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: PurchaseOrderId,
) -> Result<PurchaseOrder, AppError> {
    let row = load_purchase_order_row(tx, tenant_id, id)
        .await?
        .ok_or_else(|| AppError::from(DomainError::not_found("采购单不存在")))?;
    let mut order = map_purchase_order(&row)?;
    order.lines = load_purchase_lines(tx, tenant_id, id).await?;
    Ok(order)
}

async fn load_sales_order(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: SalesOrderId,
) -> Result<SalesOrder, AppError> {
    let row = load_sales_order_row(tx, tenant_id, id)
        .await?
        .ok_or_else(|| AppError::from(DomainError::not_found("销售单不存在")))?;
    let mut order = map_sales_order(&row)?;
    order.lines = load_sales_lines(tx, tenant_id, id).await?;
    Ok(order)
}

async fn load_purchase_lines(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    order_id: PurchaseOrderId,
) -> Result<Vec<PurchaseOrderLine>, AppError> {
    let rows = sqlx::query(
        "SELECT id, product_id, quantity, received_quantity, unit_price, unit_id, unit_name_snapshot, unit_factor, base_quantity, received_base_quantity, partner_product_name, partner_product_code FROM purchase_order_lines WHERE tenant_id=?1 AND order_id=?2 ORDER BY id",
    )
    .bind(tenant_id.to_string())
    .bind(order_id.to_string())
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    rows.iter().map(map_purchase_line).collect()
}

async fn load_sales_lines(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    order_id: SalesOrderId,
) -> Result<Vec<SalesOrderLine>, AppError> {
    let rows = sqlx::query(
        "SELECT id, product_id, quantity, shipped_quantity, unit_price, unit_id, unit_name_snapshot, unit_factor, base_quantity, shipped_base_quantity, partner_product_name, partner_product_code FROM sales_order_lines WHERE tenant_id=?1 AND order_id=?2 ORDER BY id",
    )
    .bind(tenant_id.to_string())
    .bind(order_id.to_string())
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    rows.iter().map(map_sales_line).collect()
}

async fn load_product_for_audit(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: ProductId,
) -> Result<Product, AppError> {
    let row = sqlx::query(
        "SELECT id, tenant_id, sku, name, specification, unit, base_unit_id, category_id, purchase_allowed, sales_allowed, production_consumable, manufactured, unit_group_id, reference_purchase_price, reference_sale_price, minimum_stock, maximum_stock, track_inventory, allow_negative_stock, tax_rate, note, active, created_at, updated_at, image_url FROM products WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .ok_or_else(|| DomainError::not_found("商品不存在或不属于当前租户"))?;
    map_product(&row)
}

fn map_product(row: &sqlx::sqlite::SqliteRow) -> Result<Product, AppError> {
    super::repositories::map_product(row).map_err(Into::into)
}

fn map_warehouse(row: &sqlx::sqlite::SqliteRow) -> Result<Warehouse, AppError> {
    super::repositories::map_warehouse(row).map_err(Into::into)
}

fn map_partner(row: &sqlx::sqlite::SqliteRow) -> Result<Partner, AppError> {
    super::repositories::map_partner(row).map_err(Into::into)
}

// ============ 价格策略写入端口 ============

pub struct SqlitePriceStrategyWriter {
    pool: SqlitePool,
}

impl SqlitePriceStrategyWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

async fn load_price_strategy(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: PriceStrategyId,
) -> Result<Option<PriceStrategy>, InfraError> {
    let row = sqlx::query(
        "SELECT id, tenant_id, kind, product_id, sku_id, partner_id, partner_role, price, effective_from, effective_to, remark, active, created_at, updated_at FROM price_strategies WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(&mut *tx)
    .await?;
    row.as_ref().map(map_strategy).transpose()
}

async fn replayed_price_strategy_create_id(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    key: &str,
) -> Result<Option<Uuid>, InfraError> {
    let reference_id: Option<String> = sqlx::query_scalar(
        "SELECT reference_id FROM idempotency_records WHERE tenant_id=?1 AND idempotency_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?;
    reference_id
        .map(|value| {
            Uuid::parse_str(&value).map_err(|_| InfraError::message("幂等记录的引用 ID 无效"))
        })
        .transpose()
}

#[async_trait]
impl PriceStrategyWritePort for SqlitePriceStrategyWriter {
    async fn create_strategy(
        &self,
        strategy: &PriceStrategy,
        actor: UserId,
        key: &str,
    ) -> Result<PriceStrategy, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            strategy.tenant_id,
            key,
            "price_strategy.create",
            "price_strategy",
            &strategy.id.to_string(),
        )
        .await?;
        if !inserted {
            let replay_id = replayed_price_strategy_create_id(&mut tx, strategy.tenant_id, key)
                .await?
                .ok_or_else(|| AppError::conflict("幂等记录不存在"))?;
            let saved = load_price_strategy(&mut tx, strategy.tenant_id, replay_id.into())
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他价格策略创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(saved);
        }
        sqlx::query(
            "INSERT INTO price_strategies (id, tenant_id, kind, product_id, partner_id, partner_role, price, effective_from, effective_to, remark, active, created_at, updated_at, sku_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,(SELECT b.sku_id FROM product_sku_bindings b WHERE b.tenant_id=?2 AND b.product_id=?4))"
        )
        .bind(strategy.id.to_string())
        .bind(strategy.tenant_id.to_string())
        .bind(strategy.kind.as_str())
        .bind(strategy.product_id.to_string())
        .bind(strategy.partner_id.map(|p| p.to_string()))
        .bind(strategy.partner_role.map(|r| r.as_str()))
        .bind(strategy.price.to_string())
        .bind(timestamp(strategy.effective_from))
        .bind(strategy.effective_to.map(timestamp))
        .bind(strategy.remark.clone())
        .bind(i64::from(strategy.active))
        .bind(timestamp(strategy.created_at))
        .bind(timestamp(strategy.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let saved = load_price_strategy(&mut tx, strategy.tenant_id, strategy.id)
            .await?
            .ok_or_else(|| AppError::conflict("价格策略写入后无法读取"))?;
        append_snapshot_audit(
            &mut tx,
            None,
            Some(&saved),
            strategy.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::PriceStrategy,
            strategy.id.as_uuid(),
            key,
            strategy.created_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn update_strategy(
        &self,
        strategy: &PriceStrategy,
        actor: UserId,
        key: &str,
    ) -> Result<PriceStrategy, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            strategy.tenant_id,
            key,
            "price_strategy.update",
            "price_strategy",
            &strategy.id.to_string(),
        )
        .await?;
        if !inserted {
            let saved = load_price_strategy(&mut tx, strategy.tenant_id, strategy.id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他价格策略更新请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(saved);
        }
        let previous = load_price_strategy(&mut tx, strategy.tenant_id, strategy.id)
            .await?
            .ok_or_else(|| DomainError::not_found("价格策略不存在"))?;
        sqlx::query(
            "UPDATE price_strategies SET price=?1, effective_from=?2, effective_to=?3, remark=?4, active=?5, updated_at=?6 WHERE tenant_id=?7 AND id=?8"
        )
        .bind(strategy.price.to_string())
        .bind(timestamp(strategy.effective_from))
        .bind(strategy.effective_to.map(timestamp))
        .bind(strategy.remark.clone())
        .bind(i64::from(strategy.active))
        .bind(timestamp(strategy.updated_at))
        .bind(strategy.tenant_id.to_string())
        .bind(strategy.id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let saved = load_price_strategy(&mut tx, strategy.tenant_id, strategy.id)
            .await?
            .unwrap_or_else(|| strategy.clone());
        append_snapshot_audit(
            &mut tx,
            Some(&previous),
            Some(&saved),
            strategy.tenant_id,
            actor,
            if previous.active && !saved.active {
                MasterDataAuditOperation::Deactivate
            } else if !previous.active && saved.active {
                MasterDataAuditOperation::Activate
            } else {
                MasterDataAuditOperation::Update
            },
            MasterDataAuditTargetType::PriceStrategy,
            strategy.id.as_uuid(),
            key,
            strategy.updated_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn delete_strategy(
        &self,
        tenant_id: TenantId,
        id: PriceStrategyId,
        actor: UserId,
        key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "price_strategy.delete",
            "price_strategy",
            &id.to_string(),
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        let previous = load_price_strategy(&mut tx, tenant_id, id)
            .await?
            .ok_or_else(|| DomainError::not_found("价格策略不存在"))?;
        sqlx::query("DELETE FROM price_strategies WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        append_snapshot_audit(
            &mut tx,
            Some(&previous),
            None,
            tenant_id,
            actor,
            MasterDataAuditOperation::Delete,
            MasterDataAuditTargetType::PriceStrategy,
            id.as_uuid(),
            key,
            Utc::now(),
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }
}

fn map_purchase_line(row: &sqlx::sqlite::SqliteRow) -> Result<PurchaseOrderLine, AppError> {
    Ok(PurchaseOrderLine {
        id: uuid(row, "id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        quantity: decimal(row, "quantity")?,
        received_quantity: decimal(row, "received_quantity")?,
        unit_price: decimal(row, "unit_price")?,
        unit_id: optional_uuid(row, "unit_id")?.map(Into::into),
        unit_name_snapshot: text(row, "unit_name_snapshot")?,
        unit_factor: decimal(row, "unit_factor")?,
        base_quantity: decimal(row, "base_quantity")?,
        received_base_quantity: decimal(row, "received_base_quantity")?,
        partner_product_name: optional_text(row, "partner_product_name")?,
        partner_product_code: optional_text(row, "partner_product_code")?,
    })
}

fn map_sales_line(row: &sqlx::sqlite::SqliteRow) -> Result<SalesOrderLine, AppError> {
    Ok(SalesOrderLine {
        id: uuid(row, "id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        quantity: decimal(row, "quantity")?,
        shipped_quantity: decimal(row, "shipped_quantity")?,
        unit_price: decimal(row, "unit_price")?,
        unit_id: optional_uuid(row, "unit_id")?.map(Into::into),
        unit_name_snapshot: text(row, "unit_name_snapshot")?,
        unit_factor: decimal(row, "unit_factor")?,
        base_quantity: decimal(row, "base_quantity")?,
        shipped_base_quantity: decimal(row, "shipped_base_quantity")?,
        partner_product_name: optional_text(row, "partner_product_name")?,
        partner_product_code: optional_text(row, "partner_product_code")?,
    })
}

fn map_purchase_order(row: &sqlx::sqlite::SqliteRow) -> Result<PurchaseOrder, AppError> {
    Ok(PurchaseOrder {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        order_no: text(row, "order_no")?,
        supplier_id: uuid(row, "supplier_id")?.into(),
        warehouse_id: uuid(row, "warehouse_id")?.into(),
        status: parse_purchase_status(&text(row, "status")?)?,
        lines: Vec::new(),
        total_amount: decimal(row, "total_amount")?,
        close_reason: optional_text(row, "close_reason")?,
        closed_at: optional_datetime(row, "closed_at")?,
        closed_by: optional_uuid(row, "closed_by")?.map(Into::into),
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_sales_order(row: &sqlx::sqlite::SqliteRow) -> Result<SalesOrder, AppError> {
    Ok(SalesOrder {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        order_no: text(row, "order_no")?,
        customer_id: uuid(row, "customer_id")?.into(),
        warehouse_id: uuid(row, "warehouse_id")?.into(),
        status: parse_sales_status(&text(row, "status")?)?,
        lines: Vec::new(),
        total_amount: decimal(row, "total_amount")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

#[derive(Debug)]
struct StockDeltaResult {
    quantity: Decimal,
    updated_at: DateTime<Utc>,
}

fn transition_operation(aggregate: &str, expected: &str, actual: &str) -> String {
    format!("{aggregate}.{expected}_to_{actual}")
}

fn parse_decimal(value: &str) -> Result<Decimal, AppError> {
    value
        .parse::<Decimal>()
        .map_err(|error| AppError::infrastructure(format!("无效事件数量: {error}")))
}
