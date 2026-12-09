-- 批次效期预警：每个库存批次至多一条当前预警，状态升级时递增 generation。
CREATE UNIQUE INDEX uq_users_tenant_id ON users(tenant_id, id);

CREATE TABLE expiry_alerts (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    stock_id            UUID NOT NULL,
    warehouse_id        UUID NOT NULL,
    sku_id              UUID NOT NULL,
    batch_no            TEXT NOT NULL DEFAULT '',
    expire_date         DATE NOT NULL,
    alert_type          TEXT NOT NULL CHECK (alert_type IN ('expiring', 'expired')),
    status              TEXT NOT NULL DEFAULT 'open'
                        CHECK (status IN ('open', 'handled', 'resolved')),
    generation          BIGINT NOT NULL DEFAULT 1 CHECK (generation > 0),
    first_alert_at      TIMESTAMPTZ NOT NULL,
    last_alert_at       TIMESTAMPTZ NOT NULL,
    last_seen_qty       BIGINT NOT NULL DEFAULT 0,
    handled_at          TIMESTAMPTZ,
    handled_by          UUID,
    handle_remark       TEXT CHECK (handle_remark IS NULL OR length(handle_remark) <= 500),
    resolved_at         TIMESTAMPTZ,
    created_at          TIMESTAMPTZ NOT NULL,
    updated_at          TIMESTAMPTZ NOT NULL,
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
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    alert_id            UUID NOT NULL,
    user_id             UUID NOT NULL,
    read_generation     BIGINT NOT NULL DEFAULT 0 CHECK (read_generation >= 0),
    read_at             TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (tenant_id, alert_id, user_id),
    CONSTRAINT fk_expiry_alert_reads_alert FOREIGN KEY (tenant_id, alert_id)
        REFERENCES expiry_alerts(tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT fk_expiry_alert_reads_user FOREIGN KEY (tenant_id, user_id)
        REFERENCES users(tenant_id, id)
);

CREATE INDEX idx_expiry_alert_reads_user
    ON expiry_alert_reads(tenant_id, user_id, alert_id);

CREATE TABLE expiry_webhook_configs (
    tenant_id           UUID PRIMARY KEY REFERENCES tenants(id),
    enabled             BOOLEAN NOT NULL DEFAULT FALSE,
    endpoint_url        TEXT NOT NULL DEFAULT '' CHECK (length(endpoint_url) <= 2000),
    signing_secret      TEXT NOT NULL DEFAULT '' CHECK (length(signing_secret) <= 500),
    created_at          TIMESTAMPTZ NOT NULL,
    updated_at          TIMESTAMPTZ NOT NULL,
    updated_by          UUID,
    CONSTRAINT fk_expiry_webhook_updated_by FOREIGN KEY (tenant_id, updated_by)
        REFERENCES users(tenant_id, id)
);

INSERT INTO system_settings
    (id, tenant_id, setting_key, value_json, description, updated_by)
SELECT md5(tenants.id::text || 'stock.expiry.warning_days')::uuid,
       tenants.id,
       defaults.setting_key,
       defaults.value_json::jsonb,
       defaults.description,
       NULL
FROM tenants
CROSS JOIN (
    VALUES
        ('stock.expiry.warning_days', '30', '效期提前预警天数（1-3650）；已过期批次始终预警')
) AS defaults(setting_key, value_json, description)
WHERE true
ON CONFLICT (tenant_id, setting_key) DO NOTHING;
