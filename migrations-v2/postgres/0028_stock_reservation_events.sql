-- Remaining quantity supports partial release/consumption. Each status change
-- is represented by an immutable event for audit and idempotent replay.

ALTER TABLE stock_reservations ADD COLUMN remaining_qty NUMERIC(18,4);
UPDATE stock_reservations SET remaining_qty=qty WHERE status='active';
ALTER TABLE stock_reservations ALTER COLUMN remaining_qty SET NOT NULL;
ALTER TABLE stock_reservations ALTER COLUMN source_id TYPE TEXT USING source_id::text;

CREATE TABLE stock_reservation_events (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    reservation_id      UUID NOT NULL,
    operation           TEXT NOT NULL CHECK (operation IN ('reserve','release','consume')),
    qty                 NUMERIC(18,4) NOT NULL CHECK (qty > 0),
    remaining_after     NUMERIC(18,4) NOT NULL CHECK (remaining_after >= 0),
    request_key         TEXT NOT NULL,
    created_at          TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_reservation_events_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_reservation_events_request UNIQUE (tenant_id, request_key),
    CONSTRAINT fk_reservation_events_reservation FOREIGN KEY (tenant_id, reservation_id)
        REFERENCES stock_reservations(tenant_id, id)
);

CREATE INDEX idx_reservation_events_reservation
    ON stock_reservation_events(tenant_id, reservation_id, created_at);

CREATE OR REPLACE FUNCTION validate_stock_reservation() RETURNS trigger AS $$
BEGIN
    IF NEW.remaining_qty < 0 OR NEW.remaining_qty > NEW.qty THEN
        RAISE EXCEPTION 'reservation remaining quantity is out of range';
    END IF;
    IF NEW.status='active' AND NEW.remaining_qty=0 THEN
        RAISE EXCEPTION 'active reservation must retain positive quantity';
    END IF;
    IF NEW.status<>'active' AND NEW.remaining_qty<>0 THEN
        RAISE EXCEPTION 'closed reservation must have zero remaining quantity';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_reservation_remaining_guard BEFORE INSERT OR UPDATE OF remaining_qty,status ON stock_reservations
FOR EACH ROW EXECUTE FUNCTION validate_stock_reservation();

CREATE OR REPLACE FUNCTION reject_reservation_event_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'stock_reservation_events is append-only';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_reservation_events_no_update BEFORE UPDATE OR DELETE ON stock_reservation_events
FOR EACH ROW EXECUTE FUNCTION reject_reservation_event_mutation();
