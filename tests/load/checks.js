// Проверки периметра API на живом стенде (P8-T3, шаги 3 и 6 карты).
//
// Это не нагрузка, а контрольные утверждения — по одному запросу на каждое
// требование ТЗ §12, которые нельзя проверить статическим grep-ом:
//   * публичны только `/healthz` и `/readyz`, остальное — 401 без подписи;
//   * подписанный `initData` пускает, и только «своего» пользователя;
//   * админские маршруты (P8-T2) закрыты: посторонний получает 403 `admin_only`;
//   * на ответах API нет `Access-Control-Allow-Origin` (Mini App того же домена);
//   * вебхук без секрета/с неверным секретом — 403, с верным — 200;
//   * тело сверх 128 КБ отбивается лимитом размера запроса.
//
// Запуск:
//   k6 run -e BASE_URL=http://127.0.0.1:18080 -e ADMIN_ID=-2 tests/load/checks.js

import http from 'k6/http';
import { check } from 'k6';
import { SharedArray } from 'k6/data';

const BASE_URL = (__ENV.BASE_URL || 'http://127.0.0.1:18080').replace(/\/$/, '');
const FIXTURES = __ENV.FIXTURES || '/tmp/load-initdata.json';
const WEBHOOK_PATH = __ENV.WEBHOOK_PATH || '/webhook/0123456789ab';
const WEBHOOK_SECRET = __ENV.WEBHOOK_SECRET || 'test-webhook-secret';
const INIT_DATA_HEADER = 'x-telegram-init-data';
// Пользователь, которого нет в `ADMIN_TELEGRAM_IDS` стенда.
const OUTSIDER_ID = Number(__ENV.OUTSIDER_ID || -2);

const users = new SharedArray('initdata', () => JSON.parse(open(FIXTURES)).users);

export const options = {
    vus: 1,
    iterations: 1,
    thresholds: { checks: ['rate==1'] },
};

const signed = (userId) => {
    const found = users.find((u) => u.tg_user_id === userId);
    return found ? { [INIT_DATA_HEADER]: found.init_data } : null;
};

export default function () {
    // 1. Публичные маршруты.
    const health = http.get(`${BASE_URL}/healthz`, { tags: { check: 'healthz' } });
    check(health, { 'healthz: 200': (r) => r.status === 200 });
    const ready = http.get(`${BASE_URL}/readyz`, { tags: { check: 'readyz' } });
    check(ready, { 'readyz: 200': (r) => r.status === 200 });

    // 2. API закрыто без подписи и открыто с ней.
    const meAnon = http.get(`${BASE_URL}/api/v1/me`, { tags: { check: 'me-anon' } });
    check(meAnon, { 'me без подписи: 401': (r) => r.status === 401 });

    const meSigned = http.get(`${BASE_URL}/api/v1/me`, {
        headers: signed(-1), tags: { check: 'me-signed' },
    });
    check(meSigned, {
        'me с подписью: 200': (r) => r.status === 200,
        'me: свой tg_user_id': (r) => {
            try {
                return r.json('tgUserId') === -1;
            } catch (e) {
                return false;
            }
        },
        'me: нет Access-Control-Allow-Origin': (r) => !r.headers['Access-Control-Allow-Origin'],
    });

    const tasksAnon = http.get(`${BASE_URL}/api/v1/tasks`, { tags: { check: 'tasks-anon' } });
    check(tasksAnon, { 'tasks без подписи: 401': (r) => r.status === 401 });

    // 3. Админские маршруты (P8-T2): посторонний — 403 admin_only.
    const adminAnon = http.get(`${BASE_URL}/api/v1/admin/stats`, { tags: { check: 'admin-anon' } });
    check(adminAnon, { 'admin без подписи: 401': (r) => r.status === 401 });
    const adminOutsider = http.get(`${BASE_URL}/api/v1/admin/stats`, {
        headers: signed(OUTSIDER_ID), tags: { check: 'admin-outsider' },
    });
    check(adminOutsider, {
        'admin посторонним: 403 admin_only': (r) => {
            if (r.status !== 403) {
                return false;
            }
            try {
                return r.json('error.code') === 'admin_only';
            } catch (e) {
                return false;
            }
        },
    });

    // 4. Вебхук: секрет обязателен.
    const payload = JSON.stringify({
        update_id: 910000,
        message: {
            message_id: 910000,
            date: Math.floor(Date.now() / 1000),
            text: '/tasks',
            chat: { id: -1, type: 'private' },
            from: { id: -1, first_name: 'Периметр' },
        },
    });
    const hookHeaders = { 'Content-Type': 'application/json' };
    const noSecret = http.post(`${BASE_URL}${WEBHOOK_PATH}`, payload, { tags: { check: 'webhook-nosecret' } });
    check(noSecret, { 'webhook без секрета: 403': (r) => r.status === 403 });

    const badSecret = http.post(`${BASE_URL}${WEBHOOK_PATH}`, payload, {
        headers: { ...hookHeaders, 'x-telegram-bot-api-secret-token': 'неверный-секрет' },
        tags: { check: 'webhook-badsecret' },
    });
    check(badSecret, { 'webhook с неверным секретом: 403': (r) => r.status === 403 });

    const goodSecret = http.post(`${BASE_URL}${WEBHOOK_PATH}`, payload, {
        headers: { ...hookHeaders, 'x-telegram-bot-api-secret-token': WEBHOOK_SECRET },
        tags: { check: 'webhook-secret' },
    });
    check(goodSecret, { 'webhook с секретом: 200': (r) => r.status === 200 });

    // 5. Лимит размера тела: 200 КБ при лимите 128 КБ.
    // Слой лимита отбивает запрос по длине и закрывает соединение, не вычитывая
    // тело: часть клиентов получает ответ 413 («length limit exceeded»), часть —
    // обрыв записи («broken pipe»). Отказом считается и то, и другое: тело не
    // принято. Ответ 413 отдельно подтверждён в отчёте запросом из Python.
    const oversized = http.post(`${BASE_URL}${WEBHOOK_PATH}`, 'x'.repeat(200 * 1024), {
        headers: { ...hookHeaders, 'x-telegram-bot-api-secret-token': WEBHOOK_SECRET },
        tags: { check: 'webhook-oversized' },
    });
    check(oversized, {
        'тело 200 КБ не принято (413 или обрыв)': (r) => r.status === 413 || r.status === 0,
    });
}
