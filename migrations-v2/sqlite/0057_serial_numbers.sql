-- Task 14 serial numbers: tenant-unique with explicit in/out lifecycle and specific-cost layer binding.
CREATE TABLE serial_number (
    id             TEXT PRIMARY KEY,
    tenant_id      TEXT NOT NULL REFERENCES tenants(id),
    sku_id         TEXT NOT NULL,
    warehouse_id   TEXT NOT NULL,
    serial_no      TEXT NOT NULL CHECK (length(trim(serial_no)) BETWEEN 1 AND 64),
    cost_layer_id  TEXT,
    status         TEXT NOT NULL DEFAULT 'in_stock'
                   CHECK (status IN ('in_stock','shipped','blocked')),
    reference_type TEXT CHECK (reference_type IS NULL OR length(trim(reference_type)) BETWEEN 1 AND 128),
    reference_id   TEXT CHECK (reference_id IS NULL OR length(trim(reference_id)) BETWEEN 1 AND 128),
    remark         TEXT CHECK (remark IS NULL OR length(trim(remark)) <= 500),
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    CONSTRAINT uq_serial_number_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_serial_number_tenant_no UNIQUE (tenant_id, serial_no),
    FOREIGN KEY (tenant_id, sku_id) REFERENCES skus(tenant_id, id),
    FOREIGN KEY (tenant_id, warehouse_id) REFERENCES warehouses(tenant_id, id)
);

CREATE INDEX idx_serial_number_lookup
    ON serial_number(tenant_id, sku_id, warehouse_id, status);
