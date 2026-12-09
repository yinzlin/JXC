-- 批次效期预警：每个库存批次至多一条当前预警，状态升级时递增 generation。
CREATE UNIQUE INDEX uq_users_tenant_id ON users(tenant_id, id);

CREATE TABLE expiry_alerts (
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    stock_id            TEXT NOT NULL,
    warehouse_id        TEXT NOT NULL,
    sku_id              TEXT NOT NULL,
    batch_no            TEXT NOT NULL DEFAULT '',
    expire_date         TEXT NOT NULL,
    alert_type          TEXT NOT NULL CHECK (alert_type IN ('expiring', 'expired')),
    status              TEXT NOT NULL DEFAULT 'open'
                        CHECK (status IN ('open', 'handled', 'resolved')),
    generation          INTEGER NOT NULL DEFAULT 1 CHECK (generation > 0),
    first_alert_at      TEXT NOT NULL,
    last_alert_at       TEXT NOT NULL,
    last_seen_qty       INTEGER NOT NULL DEFAULT 0,
    handled_at          TEXT,
    handled_by          TEXT,
    handle_remark       TEXT CHECK (handle_remark IS NULL OR length(handle_remark) <= 500),
    resolved_at         TEXT,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL,
    CONSTRAINT uq_expiry_alerts_stock UNIQUE (tenant_id, stock_id),
    CONSTRAINT uq_expiry_alerts_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_expiry_alerts_stock FOREIGN KEY (tenant_id, stock_id)
        REFERENCES stocks(tenant_id, id),
    CONSTRAINT fk_expiry_alerts_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_expiry_alerts_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id),
    CONSTRAINT fk_expiry_alerts_handler FOREIGN KEY (tenant_id, handled_by)
        REFERENCES users(tenant_id, id)
);

CREATE INDEX idx_expiry_alerts_scope
    ON expiry_alerts(tenant_id, warehouse_id, status, expire_date);

CREATE TABLE expiry_alert_reads (
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    alert_id            TEXT NOT NULL,
    user_id             TEXT NOT NULL,
    read_generation     INTEGER NOT NULL DEFAULT 0 CHECK (read_generation >= 0),
    read_at             TEXT NOT NULL,
    PRIMARY KEY (tenant_id, alert_id, user_id),
    CONSTRAINT fk_expiry_alert_reads_alert FOREIGN KEY (tenant_id, alert_id)
        REFERENCES expiry_alerts(tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT fk_expiry_alert_reads_user FOREIGN KEY (tenant_id, user_id)
        REFERENCES users(tenant_id, id)
);

CREATE INDEX idx_expiry_alert_reads_user
    ON expiry_alert_reads(tenant_id, user_id, alert_id);

-- URL 与签名密钥分开保存；管理 API 永不回传密钥明文。
CREATE TABLE expiry_webhook_configs (
    tenant_id           TEXT PRIMARY KEY REFERENCES tenants(id),
    enabled             INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    endpoint_url        TEXT NOT NULL DEFAULT '' CHECK (length(endpoint_url) <= 2000),
    signing_secret      TEXT NOT NULL DEFAULT '' CHECK (length(signing_secret) <= 500),
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL,
    updated_by          TEXT,
    CONSTRAINT fk_expiry_webhook_updated_by FOREIGN KEY (tenant_id, updated_by)
        REFERENCES users(tenant_id, id)
);

WITH defaults(setting_key, value_json, description) AS (
    VALUES
        ('stock.expiry.warning_days', '30', '效期提前预警天数（1-3650）；已过期批次始终预警')
)
INSERT INTO system_settings
    (id, tenant_id, setting_key, value_json, description, updated_by)
SELECT lower(hex(randomblob(16))),
       tenants.id,
       defaults.setting_key,
       defaults.value_json,
       defaults.description,
       NULL
FROM tenants
CROSS JOIN defaults
WHERE true
ON CONFLICT (tenant_id, setting_key) DO NOTHING;
