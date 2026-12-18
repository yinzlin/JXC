// 共享辅助：登录、创建夹具、幂等写。
// 仅用于小数据量"最小可跑"冒烟/回归测试，不构成 NFR-2 大数据量性能基线证据。
import http from 'k6/http';
import { check } from 'k6';

export const BASE_URL = __ENV.BASE_URL || 'http://127.0.0.1:8080';
export const USERNAME = __ENV.USERNAME || 'admin';
export const PASSWORD = __ENV.PASSWORD || 'admin12345';

export function randomString(length) {
  const alphabet = 'abcdefghijklmnopqrstuvwxyz0123456789';
  let value = '';
  for (let i = 0; i < length; i += 1) {
    value += alphabet[Math.floor(Math.random() * alphabet.length)];
  }
  return value;
}

// 登录并返回可直接放进 Cookie 请求头的会话串；登录 Cookie 名为 jxc_session。
export function login() {
  const response = http.post(
    `${BASE_URL}/api/auth/login`,
    JSON.stringify({ username: USERNAME, password: PASSWORD }),
    { headers: { 'Content-Type': 'application/json' }, tags: { kind: 'setup' } },
  );
  check(response, { 'login succeeds': (r) => r.status === 200 });
  const session = response.cookies.jxc_session && response.cookies.jxc_session[0];
  if (!session) {
    throw new Error('login response did not contain jxc_session cookie');
  }
  return `jxc_session=${session.value}`;
}

// 带幂等键的创建请求；返回 ApiResponse 的 data 部分。
export function create(path, body, cookie) {
  const response = http.post(`${BASE_URL}${path}`, JSON.stringify(body), {
    headers: {
      'Content-Type': 'application/json',
      'Idempotency-Key': `k6-setup-${path}-${randomString(12)}`,
      Cookie: cookie,
    },
    tags: { kind: 'setup' },
  });
  check(response, { 'setup write succeeds': (r) => r.status === 200 });
  return response.json('data');
}

// 建立最小夹具：1 商品（含共享 goods/SKU）+ 1 仓库；可选写入 1000 初始库存，
// 使读测试有可查询余额。写入走 /api/inventory/adjustments（legacy stock_balances）。
export function setupFixture(withStock) {
  const cookie = login();
  const suffix = randomString(8);
  const product = create('/api/products', {
    sku: `K6-${suffix}`,
    name: 'k6 最小测试商品',
    specification: null,
    unit: '件',
    create_shared_goods: true,
  }, cookie);
  const warehouse = create('/api/warehouses', {
    code: `K6-${suffix}`,
    name: 'k6 最小测试仓',
    address: null,
  }, cookie);
  if (withStock) {
    create('/api/inventory/adjustments', {
      warehouse_id: warehouse.id,
      product_id: product.id,
      quantity: '1000',
      note: 'k6 minimal seed',
    }, cookie);
  }
  return { cookie, productId: product.id, warehouseId: warehouse.id };
}
