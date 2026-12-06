CREATE TABLE _jxc_schema_generation (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    generation INTEGER NOT NULL CHECK (generation = 2),
    created_at TEXT NOT NULL
);

INSERT INTO _jxc_schema_generation (id, generation, created_at)
VALUES (1, 2, STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now'));
