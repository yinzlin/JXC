import http from 'k6/http';
import { check, sleep } from 'k6';

const baseUrl = __ENV.BASE_URL || 'http://127.0.0.1:8080';
const username = __ENV.USERNAME || 'admin';
const password = __ENV.PASSWORD || 'admin12345';

function randomString(length) {
  const alphabet = 'abcdefghijklmnopqrstuvwxyz0123456789';
  let value = '';
  for (let index = 0; index < length; index += 1) {
    value += alphabet[Math.floor(Math.random() * alphabet.length)];
  }
  return value;
}

export const options = {
  scenarios: {
    read: {
      executor: 'constant-arrival-rate',
      exec: 'readBalances',
      rate: Number(__ENV.READ_RATE || 5),
      timeUnit: '1s',
      duration: __ENV.DURATION || '2m',
      preAllocatedVUs: Number(__ENV.READ_VUS || 20),
      maxVUs: Number(__ENV.READ_VUS || 20),
    },
    write: {
      executor: 'constant-arrival-rate',
      exec: 'writeAdjustment',
      rate: Number(__ENV.WRITE_RATE || 2),
      timeUnit: '1s',
      duration: __ENV.DURATION || '2m',
      preAllocatedVUs: Number(__ENV.WRITE_VUS || 5),
      maxVUs: Number(__ENV.WRITE_VUS || 5),
    },
  },
  thresholds: {
    'http_req_duration{kind:read}': ['p(95)<300'],
    'http_req_duration{kind:write}': ['p(95)<500'],
    http_req_failed: ['rate<0.001'],
  },
};

export function setup() {
  const login = http.post(`${baseUrl}/api/auth/login`, JSON.stringify({ username, password }), {
    headers: { 'Content-Type': 'application/json' },
    tags: { kind: 'setup' },
  });
  check(login, { 'login succeeds': (response) => response.status === 200 });
  const session = login.cookies.jxc_session && login.cookies.jxc_session[0];
  if (!session) {
    throw new Error('login response did not contain jxc_session cookie');
  }
  const cookie = `jxc_session=${session.value}`;

  const suffix = randomString(8);
  const product = create('/api/products', {
    sku: `PERF-${suffix}`,
    name: '性能测试商品',
    specification: null,
    unit: '件',
    create_shared_goods: true,
  }, cookie);
  const warehouse = create('/api/warehouses', {
    code: `PERF-${suffix}`,
    name: '性能测试仓',
    address: null,
  }, cookie);
  create('/api/inventory/adjustments', {
    warehouse_id: warehouse.id,
    product_id: product.id,
    quantity: '1000',
    note: 'performance baseline seed',
  }, cookie);
  return { productId: product.id, warehouseId: warehouse.id, cookie };
}

function create(path, body, cookie) {
  const response = http.post(`${baseUrl}${path}`, JSON.stringify(body), {
    headers: {
      'Content-Type': 'application/json',
      'Idempotency-Key': `setup-${path}-${randomString(12)}`,
      Cookie: cookie,
    },
    tags: { kind: 'setup' },
  });
  check(response, { 'setup write succeeds': (value) => value.status === 200 });
  return response.json('data');
}

export function readBalances(data) {
  const response = http.get(
    `${baseUrl}/api/inventory/balances?product_id=${data.productId}&limit=20&offset=0`,
    { tags: { kind: 'read' }, headers: { Cookie: data.cookie } },
  );
  check(response, {
    'read status is 200': (value) => value.status === 200,
    'read envelope has data': (value) => value.json('data.items') !== undefined,
  });
  sleep(0.2);
}

export function writeAdjustment(data) {
  const response = http.post(
    `${baseUrl}/api/inventory/adjustments`,
    JSON.stringify({
      warehouse_id: data.warehouseId,
      product_id: data.productId,
      quantity: '1',
      note: 'k6 write baseline',
    }),
    {
      headers: {
        'Content-Type': 'application/json',
        'Idempotency-Key': randomString(24),
        Cookie: data.cookie,
      },
      tags: { kind: 'write' },
    },
  );
  check(response, { 'write status is 200': (value) => value.status === 200 });
  sleep(0.5);
}
