// Нагрузочное испытание «Планир» (P8-T3, шаги 2 и 4 карты).
//
// Что измеряем и почему именно так:
//   * «500 RPS» из ТЗ — это скорость запросов, а не число виртуальных
//     пользователей. Поэтому основная цель — сценарий `target` на
//     `constant-arrival-rate` ровно 500 запросов/с: он и проверяет AC
//     «p95 < 1 c при 500 RPS»;
//   * сценарий `ramp` поднимает нагрузку постепенно и нужен, чтобы назвать
//     фактический потолок машины (где именно упираемся), если 500 RPS не
//     достигаются.
//
// Запросы идут по реальным маршрутам приложения с подписанным `initData`
// (заголовок `x-telegram-init-data`): фикстуры готовит
// `tests/load/gen_initdata.py`. Пользователи — сидированные (`tg_user_id`
// от -1 до -N), чтобы нагрузка не задевала чужие строки, и распределены по VU.
//
// Запуск (стенд поднят, фикстуры сгенерированы):
//   k6 run -e BASE_URL=http://127.0.0.1:18080 -e PROFILE=both tests/load/load.js
//   PROFILE=target — только AC-сценарий, PROFILE=ramp — только поиск потолка.

import http from 'k6/http';
import { check } from 'k6';
import { SharedArray } from 'k6/data';

const BASE_URL = (__ENV.BASE_URL || 'http://127.0.0.1:18080').replace(/\/$/, '');
const FIXTURES = __ENV.FIXTURES || '/tmp/load-initdata.json';
const INIT_DATA_HEADER = 'x-telegram-init-data';
const PROFILE = __ENV.PROFILE || 'both';

// Профиль по умолчанию — AC из ТЗ: p95 < 1 c при 500 RPS.
const TARGET_RATE = Number(__ENV.TARGET_RATE || 500);
const TARGET_HOLD = __ENV.TARGET_HOLD || '60s';
const MAX_VUS = Number(__ENV.MAX_VUS || 400);

let fixtures;
try {
    fixtures = new SharedArray('initdata', () => JSON.parse(open(FIXTURES)).users);
} catch (e) {
    throw new Error(`не прочитаны фикстуры ${FIXTURES}: сначала запустите ` +
        `python3 tests/load/gen_initdata.py (${e})`);
}

function buildOptions() {
    const thresholds = {
        // AC1: p95 < 1 c на целевой нагрузке. Порог висит только на сценарии
        // `target` — на разгоне p95 заведомо хуже, и это не отказ.
        'http_req_duration{scenario:target}': ['p(95)<1000'],
        'http_req_failed{scenario:target}': ['rate<0.01'],
        checks: ['rate>0.99'],
    };
    const scenarios = {};
    if (PROFILE === 'both' || PROFILE === 'target') {
        scenarios.target = {
            executor: 'constant-arrival-rate',
            rate: TARGET_RATE,
            timeUnit: '1s',
            duration: TARGET_HOLD,
            preAllocatedVUs: Math.min(200, MAX_VUS),
            maxVUs: MAX_VUS,
            exec: 'apiFlow',
        };
    }
    if (PROFILE === 'both' || PROFILE === 'ramp') {
        scenarios.ramp = {
            executor: 'ramping-arrival-rate',
            startRate: 50,
            timeUnit: '1s',
            preAllocatedVUs: 100,
            maxVUs: MAX_VUS,
            // Разгон до заявленных целей (RAMP_TARGETS=1000,2000,3000):
            // если 500 RPS держатся с запасом, видно, где начинается
            // деградация, и это и есть потолок машины.
            stages: (__ENV.RAMP_TARGETS || '200,500,800').split(',').map((target) => ({
                target: Number(target.trim()),
                duration: __ENV.RAMP_STEP || '30s',
            })),
            startTime: PROFILE === 'both' ? TARGET_HOLD : '0s',
            exec: 'apiFlow',
        };
    }
    return {
        scenarios,
        thresholds,
        discardResponseBodies: false,
        summaryTrendStats: ['avg', 'min', 'med', 'p(90)', 'p(95)', 'p(99)', 'max'],
        tags: { suite: 'p8-t3-load' },
    };
}

export const options = buildOptions();

/** Пара «пользователь — подписанный initData» для текущего VU. */
function currentUser() {
    const index = (__VU * 7 + __ITER) % fixtures.length;
    return fixtures[index];
}

/**
 * Один проход: профиль пользователя и список его задач — два самых частых
 * чтения Mini App. Обновление профиля (`PUT /api/v1/me`) не дёргаем: это
 * запись, и на 500 RPS она бы упёрлась в блокировки строк, а не в HTTP-слой.
 */
export function apiFlow() {
    const user = currentUser();
    const headers = { [INIT_DATA_HEADER]: user.init_data };

    const me = http.get(`${BASE_URL}/api/v1/me`, {
        headers,
        tags: { endpoint: 'me' },
        timeout: '10s',
    });
    check(me, {
        'me: 200': (r) => r.status === 200,
        'me: тот же пользователь': (r) => {
            try {
                return r.json('tgUserId') === user.tg_user_id;
            } catch (e) {
                return false;
            }
        },
    });

    const tasks = http.get(`${BASE_URL}/api/v1/tasks?limit=20`, {
        headers,
        tags: { endpoint: 'tasks' },
        timeout: '10s',
    });
    check(tasks, {
        'tasks: 200': (r) => r.status === 200,
        'tasks: непустой список': (r) => {
            try {
                return Array.isArray(r.json('tasks')) && r.json('tasks').length > 0;
            } catch (e) {
                return false;
            }
        },
    });
}

/** Публичный health — дешёвый запрос, чтобы видеть потолок самого HTTP-слоя. */
export function healthFlow() {
    const res = http.get(`${BASE_URL}/healthz`, { tags: { endpoint: 'healthz' }, timeout: '5s' });
    check(res, { 'healthz: 200': (r) => r.status === 200 });
}

export function handleSummary(data) {
    const pick = (metric, stat) => {
        const m = data.metrics[metric];
        return m && m.values ? m.values[stat] : undefined;
    };
    const fmt = (value, digits = 0) => (value === undefined ? 'n/a' : Number(value).toFixed(digits));
    const lines = [];
    lines.push('── нагрузка (P8-T3) ─────────────────────────────');
    lines.push(`сценарий ${PROFILE}, железо: ${__ENV.CPU_NOTE || 'локальный стенд'}`);
    lines.push(`http_reqs: ${fmt(pick('http_reqs', 'count'))} всего, ` +
        `${fmt(pick('http_reqs', 'rate'), 1)} зап/с в среднем`);
    lines.push(`p95: ${fmt(pick('http_req_duration', 'p(95)'))} мс, ` +
        `p99: ${fmt(pick('http_req_duration', 'p(99)'))} мс, ` +
        `медиана: ${fmt(pick('http_req_duration', 'med'))} мс`);
    lines.push(`ошибок запросов: ${fmt((pick('http_req_failed', 'rate') || 0) * 100, 2)}%`);
    lines.push(`проверок пройдено: ${fmt((pick('checks', 'rate') || 0) * 100, 2)}%`);
    // eslint-disable-next-line no-console
    console.log(lines.join('\n'));
    return {};
}
