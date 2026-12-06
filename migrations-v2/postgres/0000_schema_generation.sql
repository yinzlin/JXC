CREATE TABLE _jxc_schema_generation (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    generation INTEGER NOT NULL CHECK (generation = 2),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO _jxc_schema_generation (id, generation)
VALUES (1, 2);
