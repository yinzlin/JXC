ALTER TABLE product_aliases
    ADD COLUMN alias_type TEXT NOT NULL DEFAULT 'name',
    ADD CONSTRAINT product_aliases_type_check CHECK (alias_type = 'name');
ALTER TABLE warehouse_aliases
    ADD COLUMN alias_type TEXT NOT NULL DEFAULT 'name',
    ADD CONSTRAINT warehouse_aliases_type_check CHECK (alias_type = 'name');
ALTER TABLE partner_aliases
    ADD COLUMN alias_type TEXT NOT NULL DEFAULT 'name',
    ADD CONSTRAINT partner_aliases_type_check CHECK (alias_type IN ('name', 'code')),
    ADD CONSTRAINT partner_aliases_code_length_check CHECK (
        alias_type = 'name' OR (source = 'manual' AND char_length(name) BETWEEN 1 AND 64)
    );

ALTER TABLE product_aliases DROP CONSTRAINT product_aliases_owner_sort_unique;
ALTER TABLE warehouse_aliases DROP CONSTRAINT warehouse_aliases_owner_sort_unique;
ALTER TABLE partner_aliases DROP CONSTRAINT partner_aliases_owner_sort_unique;
ALTER TABLE product_aliases
    ADD CONSTRAINT product_aliases_owner_type_sort_unique UNIQUE (tenant_id, owner_id, alias_type, sort_order);
ALTER TABLE warehouse_aliases
    ADD CONSTRAINT warehouse_aliases_owner_type_sort_unique UNIQUE (tenant_id, owner_id, alias_type, sort_order);
ALTER TABLE partner_aliases
    ADD CONSTRAINT partner_aliases_owner_type_sort_unique UNIQUE (tenant_id, owner_id, alias_type, sort_order);

DROP INDEX product_aliases_manual_name_unique;
DROP INDEX warehouse_aliases_manual_name_unique;
DROP INDEX partner_aliases_manual_name_unique;
CREATE UNIQUE INDEX product_aliases_manual_name_unique
    ON product_aliases (tenant_id, owner_id, alias_type, name) WHERE source = 'manual';
CREATE UNIQUE INDEX warehouse_aliases_manual_name_unique
    ON warehouse_aliases (tenant_id, owner_id, alias_type, name) WHERE source = 'manual';
CREATE UNIQUE INDEX partner_aliases_manual_name_unique
    ON partner_aliases (tenant_id, owner_id, alias_type, name) WHERE source = 'manual';
