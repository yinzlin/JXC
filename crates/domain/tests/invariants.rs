use jxc_domain::{
    Alias, AliasType, DomainError, MovementType, NameOwnerKind, Partner, PartnerId, PartnerKind,
    Product, ProductId, PurchaseOrder, PurchaseOrderLine, PurchaseOrderStatus, ReceiptLine,
    SalesOrder, SalesOrderLine, SalesOrderStatus, ShipmentLine, StockMovement, TenantId, UserId,
    Warehouse, WarehouseId,
};
use rust_decimal::Decimal;

fn tenant() -> TenantId {
    TenantId::new()
}

fn product() -> ProductId {
    ProductId::new()
}

fn purchase(quantity: Decimal) -> PurchaseOrder {
    PurchaseOrder::new(
        tenant(),
        "PO-TEST-1".into(),
        PartnerId::new(),
        WarehouseId::new(),
        vec![PurchaseOrderLine::new(product(), quantity, Decimal::new(1250, 2)).unwrap()],
    )
    .unwrap()
}

fn sales(quantity: Decimal) -> SalesOrder {
    SalesOrder::new(
        tenant(),
        "SO-TEST-1".into(),
        PartnerId::new(),
        WarehouseId::new(),
        vec![SalesOrderLine::new(product(), quantity, Decimal::new(990, 2)).unwrap()],
    )
    .unwrap()
}

#[test]
fn code_aliases_are_partner_only_and_use_code_length_limit() {
    let tenant_id = tenant();
    let partner_id = uuid::Uuid::new_v4();
    let alias = Alias::new_with_type(
        tenant_id,
        NameOwnerKind::Partner,
        partner_id,
        AliasType::Code,
        "  OLD-001  ".into(),
    )
    .unwrap();
    assert_eq!(alias.name, "OLD-001");
    assert!(
        Alias::new_with_type(
            tenant_id,
            NameOwnerKind::Product,
            uuid::Uuid::new_v4(),
            AliasType::Code,
            "OLD-001".into(),
        )
        .is_err()
    );
    assert!(
        Alias::new_with_type(
            tenant_id,
            NameOwnerKind::Partner,
            partner_id,
            AliasType::Code,
            "x".repeat(65),
        )
        .is_err()
    );
}

#[test]
fn purchase_state_machine_supports_partial_and_complete_receipts() {
    let mut order = purchase(Decimal::from(10));
    order.submit().unwrap();
    let line_id = order.lines[0].id;

    order
        .receive(&[ReceiptLine {
            line_id,
            quantity: Decimal::from(4),
        }])
        .unwrap();
    assert_eq!(order.status, PurchaseOrderStatus::PartiallyReceived);
    assert_eq!(order.lines[0].remaining(), Decimal::from(6));

    order
        .receive(&[ReceiptLine {
            line_id,
            quantity: Decimal::from(6),
        }])
        .unwrap();
    assert_eq!(order.status, PurchaseOrderStatus::Completed);
    assert_eq!(order.total_amount, Decimal::new(12500, 2));
}

#[test]
fn purchase_short_close_preserves_differences_and_blocks_more_receipts() {
    let operator = UserId::new();
    let mut order = purchase(Decimal::from(10));
    assert!(order.close_short("未交", operator).is_err(), "草稿不能结案");
    order.submit().unwrap();
    let line_id = order.lines[0].id;
    order
        .receive(&[ReceiptLine {
            line_id,
            quantity: Decimal::from(4),
        }])
        .unwrap();

    assert!(order.close_short("  ", operator).is_err());
    let shortages = order.close_short("供应商不再补发", operator).unwrap();
    assert_eq!(shortages, vec![(line_id, Decimal::from(6))]);
    assert_eq!(order.status, PurchaseOrderStatus::ClosedShort);
    assert_eq!(order.close_reason.as_deref(), Some("供应商不再补发"));
    assert_eq!(order.closed_by, Some(operator));
    assert!(order.closed_at.is_some());
    assert_eq!(order.lines[0].received_quantity, Decimal::from(4));
    assert_eq!(order.lines[0].remaining(), Decimal::from(6));
    assert!(
        order
            .receive(&[ReceiptLine {
                line_id,
                quantity: Decimal::from(1),
            }])
            .is_err(),
        "短交结案后禁止继续到货"
    );

    let mut completed = purchase(Decimal::from(2));
    completed.submit().unwrap();
    completed
        .receive(&[ReceiptLine {
            line_id: completed.lines[0].id,
            quantity: Decimal::from(2),
        }])
        .unwrap();
    assert!(completed.close_short("无差异", operator).is_err());
}

#[test]
fn failed_purchase_receipt_does_not_partially_mutate_the_aggregate() {
    let mut order = purchase(Decimal::from(10));
    order.submit().unwrap();
    order
        .lines
        .push(PurchaseOrderLine::new(product(), Decimal::from(5), Decimal::ONE).unwrap());
    let before = order.clone();

    let result = order.receive(&[
        ReceiptLine {
            line_id: order.lines[0].id,
            quantity: Decimal::from(1),
        },
        ReceiptLine {
            line_id: order.lines[1].id,
            quantity: Decimal::from(6),
        },
    ]);

    assert!(result.is_err());
    assert_eq!(order, before);
}

#[test]
fn sales_state_machine_supports_partial_and_complete_shipments() {
    let mut order = sales(Decimal::from(10));
    order.submit().unwrap();
    let line_id = order.lines[0].id;

    order
        .ship(&[ShipmentLine {
            line_id,
            quantity: Decimal::from(3),
        }])
        .unwrap();
    assert_eq!(order.status, SalesOrderStatus::PartiallyShipped);

    order
        .ship(&[ShipmentLine {
            line_id,
            quantity: Decimal::from(7),
        }])
        .unwrap();
    assert_eq!(order.status, SalesOrderStatus::Completed);
    assert_eq!(order.total_amount, Decimal::new(9900, 2));
}

#[test]
fn failed_sales_shipment_does_not_partially_mutate_the_aggregate() {
    let mut order = sales(Decimal::from(10));
    order.submit().unwrap();
    order
        .lines
        .push(SalesOrderLine::new(product(), Decimal::from(5), Decimal::ONE).unwrap());
    let before = order.clone();

    let result = order.ship(&[
        ShipmentLine {
            line_id: order.lines[0].id,
            quantity: Decimal::from(1),
        },
        ShipmentLine {
            line_id: order.lines[1].id,
            quantity: Decimal::from(6),
        },
    ]);

    assert!(result.is_err());
    assert_eq!(order, before);
}

#[test]
fn completed_and_cancelled_orders_reject_invalid_transitions() {
    let mut purchase = purchase(Decimal::ONE);
    purchase.submit().unwrap();
    purchase.cancel().unwrap();
    assert!(matches!(
        purchase.submit(),
        Err(DomainError::InvalidState { .. })
    ));

    let mut sales = sales(Decimal::ONE);
    sales.submit().unwrap();
    sales.cancel().unwrap();
    assert!(matches!(
        sales.submit(),
        Err(DomainError::InvalidState { .. })
    ));
}

#[test]
fn master_data_normalizes_keys_and_rejects_empty_values() {
    let product = Product::new(
        tenant(),
        " sku-001 ".into(),
        " 商品 ".into(),
        None,
        " 件 ".into(),
    )
    .unwrap();
    assert_eq!(product.sku, "SKU-001");
    assert_eq!(product.name, "商品");
    assert_eq!(product.unit, "件");

    let warehouse = Warehouse::new(tenant(), " wh-1 ".into(), " 主仓 ".into(), None).unwrap();
    assert_eq!(warehouse.code, "WH-1");

    let partner = Partner::new(
        tenant(),
        PartnerKind::Supplier,
        " s-1 ".into(),
        " 供应商 ".into(),
        None,
        None,
    )
    .unwrap();
    assert_eq!(partner.code, "S-1");
    assert!(Product::new(tenant(), " ".into(), "商品".into(), None, "件".into()).is_err());
}

#[test]
fn stock_movement_rejects_non_positive_quantity_and_negative_balance() {
    let args = (
        tenant(),
        WarehouseId::new(),
        product(),
        MovementType::AdjustmentIn,
        Decimal::ZERO,
        Decimal::ZERO,
        "adjustment".into(),
        "test".into(),
        None,
    );
    assert!(
        StockMovement::new(
            args.0, args.1, args.2, args.3, args.4, args.5, args.6, args.7, args.8
        )
        .is_err()
    );

    assert!(
        StockMovement::new(
            tenant(),
            WarehouseId::new(),
            product(),
            MovementType::AdjustmentOut,
            Decimal::ONE,
            Decimal::NEGATIVE_ONE,
            "adjustment".into(),
            "test".into(),
            None,
        )
        .is_err()
    );
}
