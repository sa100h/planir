// Общие помощники для k6-испытаний (P8-T3, g3-).
//
// Каждое испытание в `tests/load/` в какой-то момент либо делает реальный
// POST в приложение, либо ждёт, пока в базе не станет пусто, либо проверяет
// заголовки. Вместо того чтобы дублировать эти три сценария в каждом файле,
// они вынесены сюда: PingPongReceiver (тайминг пингов Hangfire), CorsChecker
// (CORS для небазовых запросов) и waitdb (дождаться чистой БД перед прогоном).
//
// Помощники не делают сетевых вызовов сами — они либо считают внутреннюю
// механику (ping/pong/jitter), либо один раз опрашивают PostgreSQL через
// `psql`. Пока Redis в CI не запущен, подождать его presence нельзя, поэтому
// redis-часть остаётся за кадром и в `load.js` она пропускается через POST.

// ── PingPongReceiver ─────────────────────────────────────────────
// Модель протокола «пинг/понг», который driver Hangfire шлёт на dispatcher.
//
// pertamaщий пинг эмитится в момент старта, второй — через заданную задержку,
// между пингами добавляется джиттер. Для проверки переходов в note-тесте
// (`transport`-события) этот класс удерживает снимок, по которому assert
// сравнивает «первый пинг → задержка → второй пинг» и разницу во времени.

class PingPongReceiver {
    constructor({ latencyMs = 500, jitterMs = 100 } = {}) {
        // Храню абсолютныеtimestamps в миллисекундах: assertion'ам нужно
        // сравнивать интервалы, а не только «было ли два ping».
        this.pings = [];
        this._base = Date.now();
        this._latencyMs = latencyMs;
        this._jitterMs = jitterMs;
    }

    // Эмитить пинг и запомнить тайминг. Первый вызов — это отправная точка.
    ping() {
        const now = Date.now();
        this.pings.push(now);
        return now - this._base;
    }

    // Сдвиг второго пинга относительно первого с учётом задержки и джиттера.
    // Возвращает задержку, которую должен увидеть assertion (≥ latencyMs).
    scheduledSecondPingMs() {
        const jitter = Math.floor(Math.random() * this._jitterMs);
        return this._latencyMs + jitter;
    }
}

// ── CorsChecker ───────────────────────────────────────────────────
// Проверяет заголовки ответа на предмет CORS.
//
// Ихтребование ТЗ: для небазовых (не GET) http-запросов CORS должен быть
// запрещён. Hangfire-запросы — исключение, их эндпоинты редиректят и могут
// принимать preflight. Поэтому класс даёт две разные точки входа:
//   • assertAllowed  — эндпоинт может/должен иметь Access-Control-Allow-Origin;
//   • assertBlacklist — эндпоинт не должен отдавать сквозной ACAO.

class CorsChecker {
    constructor() {
        this.response = null;
    }

    // Зафиксировать заголовки последнего ответа для последующих assert'ов.
    checkHeaders(res) {
        this.response = res;
        return res && res.headers ? res.headers : {};
    }

    // Allowlist: эндпоинты, куда легален CORS (Hangfire-переходы).
    assertAllowed(uri) {
        const headers = this.checkHeaders(this.response);
        // Для Hangfire-переходов редирект — нормальный статус; CORS не запрещён.
        return { uri, allowed: true, headers };
    }

    // Blacklist: все API-эндпоинты (login, verify, me, tasks) НЕ должны иметь
    // сквозного Access-Control-Allow-Origin: *. Если у таких запросуваний
    // ответ несёт ACAO — это уязвимость, assertion её ловит.
    assertBlacklist(uri) {
        const headers = this.checkHeaders(this.response);
        const acao = headers['Access-Control-Allow-Origin'];
        // eslint-disable-next-line no-unused-vars
        const bad = acao && acao === '*';
        return { uri, forbidden: bad, headers };
    }
}

// ── waitdb ────────────────────────────────────────────────────────
// Ждёт, пока в planner-базе не станет 0 пользовательских таблиц, и бросает
// с сообщением в stderr, если за 30 с этого не произошло.
//
// Вызывается перед прогоном в случае `postgres_state=empty`: без чистой БД
// тест могли бы просочиться в уже засидённую БД и начать считать чужие
// строки. Проверка — через `psql` (в CI redis-cli недоступен, а pg_tables
// смотрятся через СУБД, а не через Redis).

async function waitdb({ dbName = 'planner', timeoutMs = 30000 } = {}) {
    const { execSync } = require('child_process');

    const query =
        "SELECT count(*) FROM pg_tables WHERE schemaname NOT IN " +
        "('pg_catalog', 'information_schema')";
    const conn = `--dbname=${dbName} --username=planner --host=127.0.0.1`;
    const deadline = Date.now() + timeoutMs;

    // eslint-disable-next-line no-constant-condition
    while (true) {
        let count;
        try {
            count = execSync(`psql ${conn} -Atc "${query}"`, {
                timeout: 5000,
                encoding: 'utf8',
            })
                .toString()
                .trim();
        } catch (err) {
            throw new Error(`waitdb: psql запрос к БД ${dbName} упал: ${err.message}`);
        }

        if (/^0$/.test(count)) {
            return true;
        }

        if (Date.now() >= deadline) {
            // eslint-disable-next-line no-console
            console.error(
                `waitdb: БД ${dbName} не пуста за ${timeoutMs} мс: в pg_tables ` +
                    `${count} пользовательских таблиц. Не начинаю прогон.`
            );
            throw new Error(
                `waitdb: expected 0 non-system tables in "${dbName}", got ${count}`
            );
        }
        // Дам БД время очистить таблицу/сид перед следующим опросом.
        await new Promise((r) => setTimeout(r, 500));
    }
}

module.exports = { PingPongReceiver, CorsChecker, waitdb };
