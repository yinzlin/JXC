-- Task 13 import batches: raw rows, mapping decisions and source-document
-- idempotency. PostgreSQL stores scores as NUMERIC(6,4) fractions.
CREATE TABLE import_batch (
    id             UUID PRIMARY KEY,
    tenant_id      UUID NOT NULL REFERENCES tenants(id),
    source_system  VARCHAR(64) NOT NULL CHECK (char_length(source_system) BETWEEN 1 AND 64),
    scope          VARCHAR(32) NOT NULL CHECK (scope IN
        ('master_data','opening','history_archive','running_bills')),
    status         VARCHAR(32) NOT NULL CHECK (status IN
        ('pending','matching','importing','verifying','done','failed','rolled_back')),
    total_rows     INTEGER NOT NULL DEFAULT 0 CHECK (total_rows >= 0),
    matched_rows   INTEGER NOT NULL DEFAULT 0 CHECK (matched_rows >= 0),
    conflict_rows  INTEGER NOT NULL DEFAULT 0 CHECK (conflict_rows >= 0),
    created_by     UUID REFERENCES users(id),
    created_at     TIMESTAMPTZ NOT NULL,
    finished_at    TIMESTAMPTZ,
    CONSTRAINT uq_import_batch_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT ck_import_batch_counts
        CHECK (matched_rows + conflict_rows <= total_rows)
);

CREATE INDEX idx_import_batch_status
    ON import_batch(tenant_id, status, created_at DESC);

CREATE TABLE import_staging (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    batch_id            UUID NOT NULL REFERENCES import_batch(id) ON DELETE CASCADE,
    row_no              INTEGER NOT NULL CHECK (row_no > 0),
    raw_json            JSONB NOT NULL,
    row_status          VARCHAR(32) NOT NULL CHECK (row_status IN
        ('pending','matched','conflict','imported','error','rolled_back')),
    target_sku_id       UUID REFERENCES skus(id),
    target_partner_id   UUID REFERENCES partners(id),
    target_warehouse_id UUID REFERENCES warehouses(id),
    match_score         NUMERIC(6,4) CHECK (match_score IS NULL OR match_score BETWEEN 0 AND 1),
    error_message       TEXT,
    CONSTRAINT uq_import_staging_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_import_staging_row UNIQUE (batch_id, row_no),
    FOREIGN KEY (tenant_id, batch_id) REFERENCES import_batch(tenant_id, id)
);

CREATE INDEX idx_import_staging_status
    ON import_staging(tenant_id, batch_id, row_status);

CREATE TABLE import_source_document (
    id             UUID PRIMARY KEY,
    tenant_id      UUID NOT NULL REFERENCES tenants(id),
    source_system  VARCHAR(64) NOT NULL CHECK (char_length(source_system) BETWEEN 1 AND 64),
    source_doc_no  VARCHAR(128) NOT NULL CHECK (char_length(source_doc_no) BETWEEN 1 AND 128),
    batch_id       UUID NOT NULL REFERENCES import_batch(id),
    status         VARCHAR(32) NOT NULL CHECK (status IN
        ('staged','imported','conflict','reversed')),
    created_at     TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_import_source_document_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_import_source_document_key
        UNIQUE (tenant_id, source_system, source_doc_no),
    FOREIGN KEY (tenant_id, batch_id) REFERENCES import_batch(tenant_id, id)
);

CREATE INDEX idx_import_source_document_batch
    ON import_source_document(tenant_id, batch_id, status);
