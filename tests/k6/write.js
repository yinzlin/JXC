// 最小写基线：小数据量下对库存调整做低并发写，每次请求带唯一幂等键。
// 运行： k6 run tests/k6/write.js
//   可选： WRITE_RATE=2 DURATION=30s WRITE_VUS=5 k6 run tests/k6/write.js
// setup 只建 1 商品 1 仓；阈值沿用 NFR-2 写 P95<500ms，但同样不构成
// NFR-2 大数据量性能基线证据（见 docs/operations.md 第 6 节）。
import http from 'k6/http';
import { check, sleep } from 'k6';
import { BASE_URL, setupFixture, randomString } from './common.js';

export const options = {
  scenarios: {
    write: {
      executor: 'constant-arrival-rate',
      rate: Number(__ENV.WRITE_RATE || 2),
      timeUnit: '1s',
      duration: __ENV.DURATION || '30s',
      preAllocatedVUs: Number(__ENV.WRITE_VUS || 5),
      maxVUs: Number(__ENV.WRITE_VUS || 5),
    },
  },
  thresholds: {
    'http_req_duration{kind:write}': ['p(95)<500'],
    'http_req_failed{kind:write}': ['rate<0.001'],
  },
};

export function setup() {
  // 不预置库存：调整可正可负，避免并发下数量不足导致的非性能失败。
  return setupFixture(false);
}

export default function (data) {
  const response = http.post(
    `${BASE_URL}/api/inventory/adjustments`,
    JSON.stringify({
      warehouse_id: data.warehouseId,
      product_id: data.productId,
      quantity: '1',
      note: 'k6 minimal write',
    }),
    {
      headers: {
        'Content-Type': 'application/json',
        'Idempotency-Key': `k6-write-${randomString(24)}`,
        Cookie: data.cookie,
      },
      tags: { kind: 'write' },
    },
  );
  check(response, {
    'write 200': (r) => r.status === 200,
    'write envelope has data': (r) => r.json('data') !== undefined,
  });

  sleep(0.5);
}
