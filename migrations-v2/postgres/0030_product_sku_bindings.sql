-- Explicit migration bridge from legacy order products to v2 SKUs.
-- One default SKU per legacy product in a tenant; string equality is never
-- used implicitly by order posting.

ALTER TABLE stock_bills ADD COLUMN legacy_order_id UUID;
CREATE INDEX idx_stock_bills_legacy_order ON stock_bills(tenant_id, legacy_order_id);

CREATE TABLE product_sku_bindings (
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    product_id      UUID NOT NULL,
    sku_id          UUID NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (tenant_id, product_id),
    CONSTRAINT uq_product_sku_bindings_sku UNIQUE (tenant_id, sku_id),
    CONSTRAINT fk_product_sku_bindings_product FOREIGN KEY (tenant_id, product_id)
        REFERENCES products(tenant_id, id),
    CONSTRAINT fk_product_sku_bindings_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id)
);
