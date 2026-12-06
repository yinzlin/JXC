ALTER TABLE product_aliases
    ADD COLUMN sort_order INTEGER,
    ADD COLUMN source TEXT NOT NULL DEFAULT 'manual',
    ADD COLUMN historical_changed_at TIMESTAMPTZ,
    ADD COLUMN changed_by UUID REFERENCES users(id),
    ADD COLUMN reason TEXT;
ALTER TABLE partner_aliases
    ADD COLUMN sort_order INTEGER,
    ADD COLUMN source TEXT NOT NULL DEFAULT 'manual',
    ADD COLUMN historical_changed_at TIMESTAMPTZ,
    ADD COLUMN changed_by UUID REFERENCES users(id),
    ADD COLUMN reason TEXT;
ALTER TABLE warehouse_aliases
    ADD COLUMN sort_order INTEGER,
    ADD COLUMN source TEXT NOT NULL DEFAULT 'manual',
    ADD COLUMN historical_changed_at TIMESTAMPTZ,
    ADD COLUMN changed_by UUID REFERENCES users(id),
    ADD COLUMN reason TEXT;

-- 历史重命名可能出现同一对象改回原名（同名历史记录合法）。旧的名称唯一约束
-- 必须在回填历史别名之前移除，否则回填会因重名冲突而失败；下面末尾原本在回填后
-- 才 DROP，已前移至此。回填完成后由 partial unique index 仅约束手工别名。
ALTER TABLE product_aliases DROP CONSTRAINT IF EXISTS product_aliases_tenant_id_owner_id_name_key;
ALTER TABLE partner_aliases DROP CONSTRAINT IF EXISTS partner_aliases_tenant_id_owner_id_name_key;
ALTER TABLE warehouse_aliases DROP CONSTRAINT IF EXISTS warehouse_aliases_tenant_id_owner_id_name_key;

WITH ordered AS (
    SELECT id, ROW_NUMBER() OVER (
        PARTITION BY tenant_id, owner_id ORDER BY created_at, id
    )::INTEGER AS sort_order
    FROM product_aliases
)
UPDATE product_aliases a SET sort_order = ordered.sort_order
FROM ordered WHERE ordered.id = a.id;
WITH ordered AS (
    SELECT id, ROW_NUMBER() OVER (
        PARTITION BY tenant_id, owner_id ORDER BY created_at, id
    )::INTEGER AS sort_order
    FROM partner_aliases
)
UPDATE partner_aliases a SET sort_order = ordered.sort_order
FROM ordered WHERE ordered.id = a.id;
WITH ordered AS (
    SELECT id, ROW_NUMBER() OVER (
        PARTITION BY tenant_id, owner_id ORDER BY created_at, id
    )::INTEGER AS sort_order
    FROM warehouse_aliases
)
UPDATE warehouse_aliases a SET sort_order = ordered.sort_order
FROM ordered WHERE ordered.id = a.id;

INSERT INTO product_aliases (
    id, tenant_id, owner_id, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT h.id, h.tenant_id, h.owner_id, h.old_name,
       COALESCE(existing.max_order, 0) + ROW_NUMBER() OVER (
           PARTITION BY h.tenant_id, h.owner_id ORDER BY h.changed_at, h.id
       )::INTEGER,
       'rename', TRUE, h.changed_at, h.changed_by, h.reason, h.changed_at, h.changed_at
FROM product_name_history h
LEFT JOIN (
    SELECT tenant_id, owner_id, MAX(sort_order) AS max_order
    FROM product_aliases GROUP BY tenant_id, owner_id
) existing ON existing.tenant_id = h.tenant_id AND existing.owner_id = h.owner_id;

INSERT INTO partner_aliases (
    id, tenant_id, owner_id, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT h.id, h.tenant_id, h.owner_id, h.old_name,
       COALESCE(existing.max_order, 0) + ROW_NUMBER() OVER (
           PARTITION BY h.tenant_id, h.owner_id ORDER BY h.changed_at, h.id
       )::INTEGER,
       'rename', TRUE, h.changed_at, h.changed_by, h.reason, h.changed_at, h.changed_at
FROM partner_name_history h
LEFT JOIN (
    SELECT tenant_id, owner_id, MAX(sort_order) AS max_order
    FROM partner_aliases GROUP BY tenant_id, owner_id
) existing ON existing.tenant_id = h.tenant_id AND existing.owner_id = h.owner_id;

INSERT INTO warehouse_aliases (
    id, tenant_id, owner_id, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT h.id, h.tenant_id, h.owner_id, h.old_name,
       COALESCE(existing.max_order, 0) + ROW_NUMBER() OVER (
           PARTITION BY h.tenant_id, h.owner_id ORDER BY h.changed_at, h.id
       )::INTEGER,
       'rename', TRUE, h.changed_at, h.changed_by, h.reason, h.changed_at, h.changed_at
FROM warehouse_name_history h
LEFT JOIN (
    SELECT tenant_id, owner_id, MAX(sort_order) AS max_order
    FROM warehouse_aliases GROUP BY tenant_id, owner_id
) existing ON existing.tenant_id = h.tenant_id AND existing.owner_id = h.owner_id;

ALTER TABLE product_aliases
    ALTER COLUMN sort_order SET NOT NULL,
    ADD CONSTRAINT product_aliases_sort_order_check CHECK (sort_order > 0),
    ADD CONSTRAINT product_aliases_source_check CHECK (source IN ('manual', 'rename')),
    ADD CONSTRAINT product_aliases_rename_audit_check CHECK (
        source = 'manual' OR (active AND historical_changed_at IS NOT NULL)
    ),
    ADD CONSTRAINT product_aliases_owner_sort_unique UNIQUE (tenant_id, owner_id, sort_order);
ALTER TABLE partner_aliases
    ALTER COLUMN sort_order SET NOT NULL,
    ADD CONSTRAINT partner_aliases_sort_order_check CHECK (sort_order > 0),
    ADD CONSTRAINT partner_aliases_source_check CHECK (source IN ('manual', 'rename')),
    ADD CONSTRAINT partner_aliases_rename_audit_check CHECK (
        source = 'manual' OR (active AND historical_changed_at IS NOT NULL)
    ),
    ADD CONSTRAINT partner_aliases_owner_sort_unique UNIQUE (tenant_id, owner_id, sort_order);
ALTER TABLE warehouse_aliases
    ALTER COLUMN sort_order SET NOT NULL,
    ADD CONSTRAINT warehouse_aliases_sort_order_check CHECK (sort_order > 0),
    ADD CONSTRAINT warehouse_aliases_source_check CHECK (source IN ('manual', 'rename')),
    ADD CONSTRAINT warehouse_aliases_rename_audit_check CHECK (
        source = 'manual' OR (active AND historical_changed_at IS NOT NULL)
    ),
    ADD CONSTRAINT warehouse_aliases_owner_sort_unique UNIQUE (tenant_id, owner_id, sort_order);

CREATE UNIQUE INDEX product_aliases_manual_name_unique
    ON product_aliases (tenant_id, owner_id, name) WHERE source = 'manual';
CREATE UNIQUE INDEX partner_aliases_manual_name_unique
    ON partner_aliases (tenant_id, owner_id, name) WHERE source = 'manual';
CREATE UNIQUE INDEX warehouse_aliases_manual_name_unique
    ON warehouse_aliases (tenant_id, owner_id, name) WHERE source = 'manual';

CREATE TABLE name_display_preferences (
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('product', 'partner', 'warehouse')),
    owner_id UUID NOT NULL,
    alias_id UUID NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (tenant_id, owner_kind, owner_id)
);
CREATE INDEX name_display_preferences_alias
    ON name_display_preferences (tenant_id, alias_id);

CREATE OR REPLACE FUNCTION prevent_rename_alias_mutation()
RETURNS TRIGGER AS $$
BEGIN
    RAISE EXCEPTION 'rename aliases are immutable';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER product_aliases_rename_immutable
    BEFORE UPDATE OR DELETE ON product_aliases
    FOR EACH ROW WHEN (OLD.source = 'rename')
    EXECUTE FUNCTION prevent_rename_alias_mutation();
CREATE TRIGGER partner_aliases_rename_immutable
    BEFORE UPDATE OR DELETE ON partner_aliases
    FOR EACH ROW WHEN (OLD.source = 'rename')
    EXECUTE FUNCTION prevent_rename_alias_mutation();
CREATE TRIGGER warehouse_aliases_rename_immutable
    BEFORE UPDATE OR DELETE ON warehouse_aliases
    FOR EACH ROW WHEN (OLD.source = 'rename')
    EXECUTE FUNCTION prevent_rename_alias_mutation();

DROP TABLE product_name_history;
DROP TABLE partner_name_history;
DROP TABLE warehouse_name_history;
DROP FUNCTION prevent_name_history_mutation();
