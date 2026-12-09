-- Expose the count policies to existing tenants. Runtime defaults remain
-- strict freezing and average gain cost when a row is absent.
WITH defaults(setting_key, value_json, description) AS (
    VALUES
        ('inventory.check.freeze_mode', '"strict"'::jsonb, '盘点冻结策略：strict 冻结同批次其他作业；snapshot 允许作业并在执行前重算快照'),
        ('inventory.check.gain_cost_method', '"average"'::jsonb, '盘盈成本：average 当前正库存均价；last_receipt 同批次最近非盘点入库价；specified 明细单价')
)
INSERT INTO system_settings
    (id, tenant_id, setting_key, value_json, description, updated_by)
SELECT md5(tenants.id::text || defaults.setting_key)::uuid,
       tenants.id,
       defaults.setting_key,
       defaults.value_json,
       defaults.description,
       NULL
FROM tenants
CROSS JOIN defaults
WHERE true
ON CONFLICT (tenant_id, setting_key) DO NOTHING;
