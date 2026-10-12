// Комплексное испытание на CORS (P8-T3, AC2).
//
// Проверяет два требования ТЗ:
//   1. небазовые GET-запросы (хедер X-Requested-With) к API-эндпоинтам должны
//      получать отказ по CORS — сквозного `Access-Control-Allow-Origin` быть не
//      должно;
//   2. эндпоинты, куда легален трафик (Hangfire-переходы), не должны падать с
//      ошибкой, если CORS разрешён.
//
// В отличие от load.js, тут нет RPS: мы проходим по allaэтому списку эндпоинтов
// в формате URI/жестко задаём набор запросов иassert'им ответы. redis-
// составляющая (Hangfire-переходы) пропускается когда redis_present=='skip'.

import http from 'k6/http';
import { check } from 'k6';
import { CorsChecker } from './k6_helpers.js';

const BASE_URL = (__ENV.BASE_URL || 'http://127.0.0.1:8080').replace(/\/$/, '');
const redisPresent = __ENV.redis_present !== 'skip';

// Список эндпоинтов для проверки. `kind: 'api'` → CORS должен быть запрещён,
// `kind: 'hangfire'` → переход легален (белый список).
const endpoints = [
    { path: '/login', kind: 'api' },
    { path: '/auth/verify', kind: 'api' },
    { path: '/me', kind: 'api' },
    { path: '/tasks', kind: 'api' },
    { path: '/audit', kind: 'api' },
    // Hangfire-переходы — белый список (если redis включён).
    { path: '/noreducer/ping', kind: 'hangfire' },
    { path: '/noreducer/pong', kind: 'hangfire' },
];

export const options = {
    // Одно VU, фиксированная нагрузка: это аналитическое, а не нагрузочное испытание.
    vus: 1,
    iterations: 1,
};

export default function () {
    const checker = new CorsChecker();
    let failures = 0;

    for (const ep of endpoints) {
        const url = `${BASE_URL}${ep.path}`;

        // Небазовый запрос — заголовок, который определят preflight.
        const res = http.get(url, {
            headers: { 'X-Requested-With': 'XMLHttpRequest' },
            tags: { endpoint: ep.path, kind: ep.kind },
            timeout: '5s',
        });

        // eslint-disable-next-line no-await-in-loop
        checker.checkHeaders(res);

        if (ep.kind === 'api') {
            const r = checker.assertBlacklist(ep.path);
            failures += r.forbidden ? 1 : 0;
            check(res, {
                'no ACAO on api': !r.forbidden,
            });
        } else {
            // Hangfire-переход: CORS легален, главное — не 5xx.
            check(res, {
                'hangfire not fatal': res.status < 500,
            });
        }
    }

    // redis-present проверяется только если redis включён.
    if (!redisPresent) {
        // eslint-disable-next-line no-console
        console.log('CORS: redis-механика пропущена (redis_present=skip)');
    }

    return failures === 0;
}
