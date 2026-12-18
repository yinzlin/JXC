-- Task 15.3: PG19-only partitioned archive tables and rolling maintenance.
DO $$
BEGIN
    IF current_setting('server_version_num')::integer < 190000 THEN
        RAISE EXCEPTION
            'Task 15.3 需要 PostgreSQL 19 或更高版本，当前版本 %',
            current_setting('server_version');
    END IF;
END $$;

CREATE TABLE IF NOT EXISTS stock_flows_archive (
    id             UUID NOT NULL,
    tenant_id      UUID NOT NULL,
    warehouse_id   UUID NOT NULL,
    sku_id         UUID NOT NULL,
    batch_no       TEXT NOT NULL DEFAULT '',
    direction      TEXT NOT NULL CHECK (direction IN ('in', 'out')),
    qty            NUMERIC(18,4) NOT NULL,
    qty_after      NUMERIC(18,4) NOT NULL,
    reference_type TEXT NOT NULL,
    reference_id   TEXT NOT NULL,
    occurred_at    TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (id, occurred_at)
) PARTITION BY RANGE (occurred_at);

CREATE INDEX IF NOT EXISTS idx_stock_flows_archive_tenant_time
    ON stock_flows_archive (tenant_id, occurred_at DESC);

CREATE TABLE IF NOT EXISTS stock_cost_flows_archive (
    id          UUID NOT NULL,
    tenant_id   UUID NOT NULL,
    warehouse_id UUID NOT NULL,
    sku_id      UUID NOT NULL,
    batch_no    TEXT NOT NULL DEFAULT '',
    direction   TEXT NOT NULL CHECK (direction IN ('in', 'out', 'adjust')),
    qty         NUMERIC(18,4) NOT NULL,
    unit_cost   NUMERIC(18,6) NOT NULL,
    amount      NUMERIC(18,4) NOT NULL,
    occurred_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (id, occurred_at)
) PARTITION BY RANGE (occurred_at);

CREATE INDEX IF NOT EXISTS idx_stock_cost_flows_archive_tenant_time
    ON stock_cost_flows_archive (tenant_id, occurred_at DESC);

CREATE OR REPLACE FUNCTION jxc_ensure_monthly_partitions(
    p_table TEXT,
    p_from_month DATE,
    p_months INTEGER
) RETURNS INTEGER
LANGUAGE plpgsql
AS $$
DECLARE
    v_allowed TEXT[] := ARRAY['stock_flows_archive', 'stock_cost_flows_archive'];
    v_start DATE := date_trunc('month', p_from_month)::date;
    v_end DATE;
    v_name TEXT;
    v_created INTEGER := 0;
    i INTEGER;
BEGIN
    IF NOT (p_table = ANY(v_allowed)) THEN
        RAISE EXCEPTION '不支持的分区表：%', p_table;
    END IF;
    IF p_months IS NULL OR p_months < 0 OR p_months > 36 THEN
        RAISE EXCEPTION '预建月数必须在 0–36 之间，当前值：%', p_months;
    END IF;

    FOR i IN 0..(p_months - 1) LOOP
        v_end := (v_start + INTERVAL '1 month')::date;
        v_name := format('%s_%s', p_table, to_char(v_start, 'YYYYMM'));
        EXECUTE format(
            'CREATE TABLE IF NOT EXISTS %I PARTITION OF %I FOR VALUES FROM (%L) TO (%L)',
            v_name, p_table, v_start, v_end
        );
        v_created := v_created + 1;
        v_start := v_end;
    END LOOP;
    RETURN v_created;
END;
$$;

CREATE OR REPLACE FUNCTION jxc_detach_expired_partitions(
    p_table TEXT,
    p_before_month DATE
) RETURNS INTEGER
LANGUAGE plpgsql
AS $$
DECLARE
    v_allowed TEXT[] := ARRAY['stock_flows_archive', 'stock_cost_flows_archive'];
    v_cutoff DATE := date_trunc('month', p_before_month)::date;
    v_child RECORD;
    v_suffix TEXT;
    v_detached INTEGER := 0;
BEGIN
    IF NOT (p_table = ANY(v_allowed)) THEN
        RAISE EXCEPTION '不支持的分区表：%', p_table;
    END IF;

    FOR v_child IN
        SELECT child.relname AS name
        FROM pg_inherits inh
        JOIN pg_class parent ON parent.oid = inh.inhparent
        JOIN pg_class child ON child.oid = inh.inhrelid
        JOIN pg_namespace ns ON ns.oid = parent.relnamespace
        WHERE ns.nspname = 'public' AND parent.relname = p_table
        ORDER BY child.relname
    LOOP
        v_suffix := split_part(v_child.name, p_table || '_', 2);
        IF v_suffix ~ '^[0-9]{6}$' AND to_date(v_suffix, 'YYYYMM') < v_cutoff THEN
            EXECUTE format('ALTER TABLE %I DETACH PARTITION %I', p_table, v_child.name);
            v_detached := v_detached + 1;
        END IF;
    END LOOP;
    RETURN v_detached;
END;
$$;

CREATE OR REPLACE FUNCTION jxc_run_partition_maintenance(
    p_months_ahead INTEGER DEFAULT 2,
    p_retain_months INTEGER DEFAULT 12
) RETURNS JSONB
LANGUAGE plpgsql
AS $$
DECLARE
    v_current DATE := date_trunc('month', CURRENT_DATE)::date;
    v_cutoff DATE;
BEGIN
    IF p_months_ahead IS NULL OR p_months_ahead < 0 OR p_months_ahead > 36 THEN
        RAISE EXCEPTION '预建月数必须在 0–36 之间，当前值：%', p_months_ahead;
    END IF;
    IF p_retain_months IS NULL OR p_retain_months < 1 OR p_retain_months > 120 THEN
        RAISE EXCEPTION '保留月数必须在 1–120 之间，当前值：%', p_retain_months;
    END IF;
    v_cutoff := (v_current - make_interval(months => p_retain_months))::date;

    RETURN jsonb_build_object(
        'required_pg_major', 19,
        'stock_flows_created',
            jxc_ensure_monthly_partitions('stock_flows_archive', v_current, p_months_ahead + 1),
        'stock_flows_detached',
            jxc_detach_expired_partitions('stock_flows_archive', v_cutoff),
        'stock_cost_flows_created',
            jxc_ensure_monthly_partitions('stock_cost_flows_archive', v_current, p_months_ahead + 1),
        'stock_cost_flows_detached',
            jxc_detach_expired_partitions('stock_cost_flows_archive', v_cutoff)
    );
END;
$$;
