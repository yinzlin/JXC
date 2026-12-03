use jxc_application::{
    DefaultInventoryValuationStrategy, DefaultPriceStrategy, InventoryValuationStrategy,
    PriceStrategy,
};
use rust_decimal::Decimal;

#[test]
fn default_price_strategy_rejects_negative_values() {
    let strategy = DefaultPriceStrategy;
    assert_eq!(
        strategy.resolve(Decimal::new(1250, 2)).unwrap(),
        Decimal::new(1250, 2)
    );
    assert!(strategy.resolve(Decimal::NEGATIVE_ONE).is_err());
}

#[test]
fn default_valuation_uses_checked_decimal_multiplication() {
    let strategy = DefaultInventoryValuationStrategy;
    assert_eq!(
        strategy
            .value(Decimal::new(3, 0), Decimal::new(1250, 2))
            .unwrap(),
        Decimal::new(3750, 2)
    );
    assert!(strategy.value(Decimal::MAX, Decimal::MAX).is_err());
}
