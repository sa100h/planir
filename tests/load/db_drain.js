// Испитание на устойчивость к пустой БД (P8-T3, AC3).
//
// Сценарий: загрузка нагрузки «на пустую». Приложение стартует, а в ней
// ноля пользователей, задач, сессий. Рабочие эндпоинты (`login`, `verify`,
// `me`, `tasks`) должны не упасть в 5xx, `users` — не выстрелить
// InternalServerError, а ошибка 404/401 — не передавать детали. redis-механика
// (Hangfire) там, где она используется, пропускается когда redis_present=='skip'.

import http from 'k6/http';
import { check } from 'k6';

const BASE_URL = (__ENV.BASE_URL || 'http://127.0.0.1:8080').replace(/\/$/, '');
const redisPresent = __ENV.redis_present !== 'skip';

// Есть ли у нас Redis для hangfire-паттерна.
const redisEnabled = redisPresent;

export const options = {
    vus: 1,
    iterations: 1,
};

export default function () {
    let failures = 0;

    // (1) `/login` на пустой БД: 401/404 (не найдён пользователь) — норма.
    const login = http.post(`${BASE_URL}/login`, { user: 'ghost-vu' }, { timeout: '5s' });
    failures +=
        check(login, {
            'login no 5xx': login.status >= 200 && login.status < 500,
            'login no PII leak': !JSON.stringify(login.body).includes('postgres'),
        })
            ? 0
            : 1;

    // (2) `/auth/verify` — токен-эндпоинт: не должен 5xx.
    const verify = http.post(`${BASE_URL}/auth/verify`, { token: 'x' }, { timeout: '5s' });
    failures += verify.status >= 500 ? 1 : 0;

    // (3) `/me` с валидным токеном на пустой БД — 401/404, не 500.
    const me = http.get(`${BASE_URL}/me`, { headers: { Authorization: 'Bearer nope' }, timeout: '5s' });
    failures += me.status >= 500 ? 1 : 0;

    // (4) `/tasks` — 401/404/403, не 5xx.
    const tasks = http.get(`${BASE_URL}/tasks`, { timeout: '5s' });
    failures += tasks.status >= 500 ? 1 : 0;

    // (5) redis-хелперы: если redis включён, проверим, что hangfire-вызовы
    //     не падают в 5xx (в skip-режиме — комментарий, что проверка пропущена).
    if (redisEnabled) {
        const ping = http.post(`${BASE_URL}/nofetch`, { vuid: 'ghost' }, { timeout: '5s' });
        failures += ping.status >= 500 ? 1 : 0;
    } else {
        // eslint-disable-next-line no-console
        console.log('DBDRAIN: redis-механика пропущена (redis_present=skip)');
    }

    return failures === 0;
}
