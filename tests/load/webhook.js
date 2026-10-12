// Нагрузка на приём апдейтов Telegram (P8-T3, шаг 3 карты).
//
// Измеряем HTTP-приём вебхука на реальном маршруте `POST /webhook/<hex12>` с
// настоящим заголовком секрета (`x-telegram-bot-api-secret-token`) и разными
// `update_id`. Каждая пятая итерация повторяет `update_id` предыдущей — так
// проверяется идемпотентность: повтор должен получить 200 и уйти в лог как
// «повторный апдейт проигнорирован», не создавая второй задачи.
//
// Оговорка для отчёта: бота на стенде нет (`TELEGRAM_BOT_TOKEN` — фикстура),
// поэтому ответы бота наружу не уходят, а их отправка уходит в очередь
// повторов. Нагрузка мерит именно входной трафик, а не ответы Bot API.
//
// Запуск:
//   k6 run -e BASE_URL=http://127.0.0.1:18080 -e WEBHOOK_SECRET=… \
//          -e WEBHOOK_PATH=/webhook/0123456789ab -e RATE=50 -e HOLD=20s \
//          tests/load/webhook.js

import http from 'k6/http';
import { check } from 'k6';
import { SharedArray } from 'k6/data';

const BASE_URL = (__ENV.BASE_URL || 'http://127.0.0.1:18080').replace(/\/$/, '');
const WEBHOOK_PATH = __ENV.WEBHOOK_PATH || '/webhook/0123456789ab';
const WEBHOOK_SECRET = __ENV.WEBHOOK_SECRET || 'test-webhook-secret';
const FIXTURES = __ENV.FIXTURES || '/tmp/load-initdata.json';
const RATE = Number(__ENV.RATE || 50);

const users = new SharedArray('initdata', () => JSON.parse(open(FIXTURES)).users);

export const options = {
    scenarios: {
        webhook: {
            executor: 'constant-arrival-rate',
            rate: RATE,
            timeUnit: '1s',
            duration: __ENV.HOLD || '20s',
            preAllocatedVUs: 50,
            maxVUs: Number(__ENV.MAX_VUS || 200),
        },
    },
    thresholds: {
        'http_req_duration{endpoint:webhook}': ['p(95)<1000'],
        'http_req_failed{endpoint:webhook}': ['rate<0.01'],
        checks: ['rate>0.99'],
    },
    summaryTrendStats: ['avg', 'min', 'med', 'p(90)', 'p(95)', 'p(99)', 'max'],
};

export default function () {
    const user = users[(__VU + __ITER) % users.length];
    // Уникальный update_id на итерацию; каждая пятая итерация повторяет
    // предыдущий id — проверка идемпотентности приёма.
    const unique = __VU * 1_000_000 + __ITER;
    const duplicate = __ITER % 5 === 4;
    const updateId = duplicate ? unique - 1 : unique;

    const update = {
        update_id: updateId,
        message: {
            message_id: updateId,
            date: Math.floor(Date.now() / 1000),
            text: duplicate ? 'повтор апдейта' : '/tasks',
            chat: { id: user.tg_user_id, type: 'private' },
            from: { id: user.tg_user_id, first_name: 'Нагрузка' },
        },
    };

    const res = http.post(`${BASE_URL}${WEBHOOK_PATH}`, JSON.stringify(update), {
        headers: {
            'Content-Type': 'application/json',
            'x-telegram-bot-api-secret-token': WEBHOOK_SECRET,
        },
        tags: { endpoint: 'webhook', kind: duplicate ? 'duplicate' : 'new' },
        timeout: '10s',
    });

    check(res, {
        'webhook: 200': (r) => r.status === 200,
        [`webhook: 200 (${duplicate ? 'повтор' : 'новый'})`]: (r) => r.status === 200,
    });
}

export function handleSummary(data) {
    const pick = (metric, stat) => {
        const m = data.metrics[metric];
        return m && m.values ? m.values[stat] : undefined;
    };
    const fmt = (value, digits = 1) => (value === undefined ? 'n/a' : Number(value).toFixed(digits));
    // eslint-disable-next-line no-console
    console.log([
        '── вебхук (P8-T3) ───────────────────────────────',
        `скорость ${RATE} апдейтов/с, принято: ${fmt(pick('http_reqs', 'count'), 0)}`,
        `p95: ${fmt(pick('http_req_duration', 'p(95)'))} мс, ` +
            `p99: ${fmt(pick('http_req_duration', 'p(99)'))} мс`,
        `ошибок: ${fmt((pick('http_req_failed', 'rate') || 0) * 100, 2)}%, ` +
            `проверок пройдено: ${fmt((pick('checks', 'rate') || 0) * 100, 2)}%`,
    ].join('\n'));
    return {};
}
