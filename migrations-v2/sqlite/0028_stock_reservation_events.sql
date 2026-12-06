-- Remaining quantity supports partial release/consumption. Each status change
-- is represented by an immutable event for audit and idempotent replay.

ALTER TABLE stock_reservations ADD COLUMN remaining_qty INTEGER NOT NULL DEFAULT 0;
UPDATE stock_reservations
SET remaining_qty=CASE WHEN status='active' THEN qty ELSE 0 END;

CREATE TABLE stock_reservation_events (
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    reservation_id      TEXT NOT NULL,
    operation           TEXT NOT NULL CHECK (operation IN ('reserve','release','consume')),
    qty                 INTEGER NOT NULL CHECK (qty > 0),
    remaining_after     INTEGER NOT NULL CHECK (remaining_after >= 0),
    request_key         TEXT NOT NULL,
    created_at          TEXT NOT NULL,
    CONSTRAINT uq_reservation_events_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_reservation_events_request UNIQUE (tenant_id, request_key),
    CONSTRAINT fk_reservation_events_reservation FOREIGN KEY (tenant_id, reservation_id)
        REFERENCES stock_reservations(tenant_id, id)
);

CREATE INDEX idx_reservation_events_reservation
    ON stock_reservation_events(tenant_id, reservation_id, created_at);

CREATE TRIGGER trg_reservation_remaining_insert BEFORE INSERT ON stock_reservations
WHEN NEW.remaining_qty < 0 OR NEW.remaining_qty > NEW.qty
  OR (NEW.status='active' AND NEW.remaining_qty=0)
  OR (NEW.status<>'active' AND NEW.remaining_qty<>0)
BEGIN SELECT RAISE(ABORT, 'invalid reservation remaining quantity or status'); END;

CREATE TRIGGER trg_reservation_remaining_guard BEFORE UPDATE OF remaining_qty,status ON stock_reservations
WHEN NEW.remaining_qty < 0 OR NEW.remaining_qty > NEW.qty
  OR (NEW.status='active' AND NEW.remaining_qty=0)
  OR (NEW.status<>'active' AND NEW.remaining_qty<>0)
BEGIN SELECT RAISE(ABORT, 'invalid reservation remaining quantity or status'); END;

CREATE TRIGGER trg_reservation_events_no_update BEFORE UPDATE ON stock_reservation_events
BEGIN SELECT RAISE(ABORT, 'stock_reservation_events is append-only'); END;
CREATE TRIGGER trg_reservation_events_no_delete BEFORE DELETE ON stock_reservation_events
BEGIN SELECT RAISE(ABORT, 'stock_reservation_events is append-only'); END;
