// 最小可跑：健康检查 + 登录 + 只读冒烟，无需种子、无需写操作。
// 运行： k6 run tests/k6/smoke.js
// 这不是 NFR-2 大数据量性能基线证据，只验证 k6 与 API 通路是否可用。
import http from 'k6/http';
import { check } from 'k6';
import { BASE_URL, login } from './common.js';

export const options = {
  vus: 1,
  iterations: 3,
  thresholds: {
    http_req_failed: ['rate<0.01'],
  },
};

export default function () {
  const live = http.get(`${BASE_URL}/health/live`, { tags: { kind: 'health' } });
  check(live, {
    'live 200': (r) => r.status === 200,
    'live status ok': (r) => r.json('status') === 'ok',
  });

  const ready = http.get(`${BASE_URL}/health/ready`, { tags: { kind: 'health' } });
  check(ready, {
    'ready 200': (r) => r.status === 200,
    'ready status ready': (r) => r.json('status') === 'ready',
  });

  const cookie = login();
  const products = http.get(`${BASE_URL}/api/products?limit=5&offset=0`, {
    headers: { Cookie: cookie },
    tags: { kind: 'read' },
  });
  check(products, {
    'products 200': (r) => r.status === 200,
    'products envelope has items': (r) => r.json('data.items') !== undefined,
  });

  const stocks = http.get(`${BASE_URL}/api/v2/stocks?limit=5&offset=0`, {
    headers: { Cookie: cookie },
    tags: { kind: 'read' },
  });
  check(stocks, {
    'v2 stocks 200': (r) => r.status === 200,
    'v2 stocks envelope has data': (r) => r.json('data') !== undefined,
  });
}
