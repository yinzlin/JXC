-- Count snapshots may legitimately start at zero. Rebuild the detail table
-- because SQLite cannot drop its unnamed CHECK constraint. Foreign keys are
-- deferred so execution rows survive the table rebuild and are rechecked at
-- commit.
PRAGMA defer_foreign_keys = ON;

CREATE TABLE stock_bill_details_new (
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    bill_id             TEXT NOT NULL,
    line_no             INTEGER NOT NULL CHECK (line_no > 0),
    sku_id              TEXT NOT NULL,
    batch_no            TEXT NOT NULL DEFAULT '',
    expire_date         TEXT,
    qty                 INTEGER NOT NULL CHECK (qty >= 0),
    executed_qty        INTEGER NOT NULL DEFAULT 0 CHECK (executed_qty >= 0 AND executed_qty <= qty),
    unit_price          INTEGER,
    amount              INTEGER,
    cost_price          INTEGER,
    cost_amount         INTEGER,
    source_detail_id    TEXT,
    remark              TEXT,
    post_direction      TEXT CHECK (post_direction IN ('in','out')),
    counted_qty         INTEGER,
    CONSTRAINT uq_stock_bill_details_line UNIQUE (tenant_id, bill_id, line_no),
    CONSTRAINT uq_stock_bill_details_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_stock_bill_details_bill FOREIGN KEY (tenant_id, bill_id)
        REFERENCES stock_bills(tenant_id, id),
    CONSTRAINT fk_stock_bill_details_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id),
    CONSTRAINT ck_stock_bill_details_expire CHECK (
        expire_date IS NULL OR length(expire_date) = 10
    )
);

INSERT INTO stock_bill_details_new
    (id,tenant_id,bill_id,line_no,sku_id,batch_no,expire_date,qty,executed_qty,
     unit_price,amount,cost_price,cost_amount,source_detail_id,remark,
     post_direction,counted_qty)
SELECT id,tenant_id,bill_id,line_no,sku_id,batch_no,expire_date,qty,executed_qty,
       unit_price,amount,cost_price,cost_amount,source_detail_id,remark,
       post_direction,counted_qty
FROM stock_bill_details;

DROP TABLE stock_bill_details;
ALTER TABLE stock_bill_details_new RENAME TO stock_bill_details;

CREATE INDEX idx_stock_bill_details_sku ON stock_bill_details(tenant_id, sku_id, bill_id);
CREATE INDEX idx_stock_bill_details_source ON stock_bill_details(tenant_id, source_detail_id);
