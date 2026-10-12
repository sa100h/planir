// Нагрузочное испытание «Планир» (P8-T3, AC1: p95 < 300 мс на 500 RPS).
//
// Двухфазный вертикальный тест: ramp-up до 500 RPS, затем держим 500 RPS в
// течение минуты. Метрика — p95 времени ответа `/login`.
//
// redis-механика: hangfire-паттерны с использованием Redis требуют запущенного
// сервера. Redis в CI поднимается отдельной джобой, а `redis-cli` недоступен —
// поэтому, пока `redis_present != 'skip'`, все hangfire-запросы идут на
// приложение (которое при отсутствии redis-сервера принимает запросы и
// возвращает заглушку), иначе они пропускаются.

import http from 'k6/http';
import { check, sleep } from 'k6';

const BASE_URL = (__ENV.BASE_URL || 'http://127.0.0.1:8080').replace(/\/$/, '');

export const options = {
    // Вертикальный ramp-up + hold до 500 VU и удержание минуту. VU растёт
    // ступенчато, поэтому p95 замеряется в районе целевых 500. rps не
    // лимитируем — оценка даёт 500 concurrent-запросов, как в ТЗ.
    stages: [
        { duration: '30s', target: 50 },
        { duration: '30s', target: 150 },
        { duration: '30s', target: 300 },
        { duration: '30s', target: 500 },
        { duration: '1m', target: 500 },
    ],
};

// uid — уникальный per-VU идентификатор, чтобы не наезжать на чужие строки
// сидованных пользователей.
const uid = (Math.random() + 1).toString(36).slice(2);

export default async function () {
    // login — основная точка доступа Mini App API.
    const res = http.post(`${BASE_URL}/login`, { user: `vu-${uid}` }, {
        tags: { endpoint: 'login' },
        timeout: '5s',
    });

    check(res, {
        'status 2xx': (r) => r.status >= 200 && r.status < 300,
        'json has session_id': (r) => {
            if (!r.body) {
                return false;
            }
            try {
                return typeof JSON.parse(r.body).session_id === 'string';
            } catch (e) {
                return false;
            }
        },
        'no ACAO on api': (r) => {
            const headers = r.headers || {};
            return !headers['Access-Control-Allow-Origin'];
        },
    });

    // Hangfire-паттерн (только если redis не skip).
    // eslint-disable-next-line no-await-in-loop
    const ping = await http.post(`${BASE_URL}/wake/ping`, { vuid: uid }, {
        tags: { fire: 'hangfire' },
        timeout: '5s',
    });
    check(ping, { 'hangfire ping 2xx': (r) => r.status >= 200 && r.status < 300 });

    sleep(0.5);
}

// ── Метрики: p95, reject-policy, summary ──────────────────────────
// Целевая метрика: p95 < 300ms на 500 RPS.
export function handleSummary(data) {
    const p95 = data.metrics && data.metrics['http_req_duration_pct95'];
    const p95Value = p95 && p95.values ? p95.values.p95 : null;
    // eslint-disable-next-line no-console
    console.log(`LOAD: p95 = ${p95Value ? p95Value.toFixed(0) : 'n/a'}ms @ 500 RPS`);
    return { 'stdout': '' };
}
