WITH defaults(dictionary_type, code, name, sort_order) AS (
    VALUES
        ('settlement_method', 'cash', '现金', 0),
        ('settlement_method', 'bank_transfer', '银行转账', 10),
        ('settlement_method', 'wechat', '微信', 20),
        ('settlement_method', 'alipay', '支付宝', 30),
        ('settlement_method', 'monthly', '月结', 40),
        ('movement_type', 'purchase_receipt', '采购入库', 0),
        ('movement_type', 'purchase_return', '采购退货', 10),
        ('movement_type', 'sales_shipment', '销售出库', 20),
        ('movement_type', 'sales_return', '销售退货', 30),
        ('movement_type', 'transfer_in', '调拨入库', 40),
        ('movement_type', 'transfer_out', '调拨出库', 50),
        ('movement_type', 'other_in', '其他入库', 60),
        ('movement_type', 'other_out', '其他出库', 70),
        ('movement_type', 'inventory_gain', '盘盈入库', 80),
        ('movement_type', 'inventory_loss', '盘亏出库', 90),
        ('currency', 'CNY', '人民币', 0),
        ('price_level', 'wholesale_1', '一级批发', 0),
        ('price_level', 'wholesale_2', '二级批发', 10),
        ('price_level', 'retail', '零售', 20)
)
INSERT INTO dictionary_entries
    (id, tenant_id, dictionary_type, code, name, sort_order, active)
SELECT md5(tenants.id::text || defaults.dictionary_type || defaults.code)::uuid,
       tenants.id,
       defaults.dictionary_type,
       defaults.code,
       defaults.name,
       defaults.sort_order,
       true
FROM tenants
CROSS JOIN defaults
WHERE true
ON CONFLICT (tenant_id, dictionary_type, code) DO NOTHING;

WITH defaults(setting_key, value_json, description) AS (
    VALUES
        ('inventory.costing_method', '"moving_average"'::jsonb, '默认成本核算参数；当前尚未接入完整成本核算引擎'),
        ('industry.food.enabled', 'false'::jsonb, '食品行业可选扩展开关，默认关闭'),
        ('document.number.purchase_order', '"PO{date:yyyyMMdd}{sequence:6}"'::jsonb, '采购订单编号规则模板'),
        ('document.number.sales_order', '"SO{date:yyyyMMdd}{sequence:6}"'::jsonb, '销售订单编号规则模板'),
        ('print.template.default', '{"name":"默认模板","page_size":"A4","orientation":"portrait"}'::jsonb, '默认打印模板基础配置')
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
