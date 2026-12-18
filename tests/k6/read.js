// 最小读基线：小数据量下对 v2 库存余额与商品分页做低并发读。
// 运行： k6 run tests/k6/read.js
//   可选： READ_RATE=10 DURATION=30s READ_VUS=10 k6 run tests/k6/read.js
// setup 只建 1 商品 1 仓 1 笔初始库存；阈值沿用 NFR-2 读 P95<300ms，
// 但在大数据量种子（1 万商品 / 10 万流水 / 100 租户）缺失前，
// 本脚本只作为功能与通路冒烟，不构成性能达标证据。
import http from 'k6/http';
import { check, sleep } from 'k6';
import { BASE_URL, setupFixture } from './common.js';

export const options = {
  scenarios: {
    read: {
      executor: 'constant-arrival-rate',
      rate: Number(__ENV.READ_RATE || 5),
      timeUnit: '1s',
      duration: __ENV.DURATION || '30s',
      preAllocatedVUs: Number(__ENV.READ_VUS || 5),
      maxVUs: Number(__ENV.READ_VUS || 5),
    },
  },
  thresholds: {
    'http_req_duration{kind:read}': ['p(95)<300'],
    'http_req_failed{kind:read}': ['rate<0.001'],
  },
};

export function setup() {
  return setupFixture(true);
}

export default function (data) {
  const headers = { Cookie: data.cookie };

  const stocks = http.get(`${BASE_URL}/api/v2/stocks?limit=20&offset=0`, {
    headers,
    tags: { kind: 'read' },
  });
  check(stocks, {
    'read v2 stocks 200': (r) => r.status === 200,
    'read v2 stocks has data': (r) => r.json('data') !== undefined,
  });

  const products = http.get(`${BASE_URL}/api/products?limit=20&offset=0`, {
    headers,
    tags: { kind: 'read' },
  });
  check(products, {
    'read products 200': (r) => r.status === 200,
    'read products has items': (r) => r.json('data.items') !== undefined,
  });

  sleep(0.2);
}
