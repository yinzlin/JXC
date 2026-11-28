CREATE TABLE outbox_processed_events (
    event_id UUID PRIMARY KEY,
    processed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_outbox_processed_at ON outbox_processed_events(processed_at);
