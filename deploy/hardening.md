# P8-T2 · ужесточение окружения: контейнер, сеть, админ-доступ, логи

Документ описывает **как эксплуатировать** то, что уже закодировано, и какие
команды это подтверждают. Числа и ограничения — из фактического кода и
`deploy/compose.yaml`, а не из общих соображений.

Область карты: контейнер (non-root, read-only, caps, no-new-privileges, seccomp),
сетевые ограничения (egress), админ-доступ с аудитом, маскирование ПДн в логах.
Вне области: прод-хостинг и мониторинг (P9-T1), нагрузочные и ИБ-прогоны (P8-T3).

## 1. Контейнер

Что уже есть в образе (`Dockerfile`):

- сервис стартует **не от root**: `useradd --system --uid 1001 planner` +
  `USER planner` в стадии `runtime`. Проверка:

  ```bash
  podman build -t plansrv:local .
  podman run --rm plansrv:local id
  # uid=1001(planner) gid=1001(planner) groups=1001(planner)
  ```

- в образ попадают только два бинарника (`server`, `jobs`) и вшитая страница
  политики; компилятор и исходники остаются в стадии `builder`.
- **база runtime совпадает со сборщиком по glibc.** `rust:1.99.0` — это Debian 13
  (glibc 2.41), поэтому runtime-стадия берёт `debian:trixie-slim`, а не
  `bookworm-slim` (Debian 12, glibc 2.36): бинарник, собранный сборщиком, в
  bookworm не запускается (`version 'GLIBC_2.38' not found`). Меняется тег
  `rust:*` — меняется и тег базы runtime.
- **сборка проверяет, что в образ попал настоящий бинарник**: `/app/server
  --version` обязан напечатать `plannir …` (и размер больше 5 МБ). Это не
  паранойя: до карты P8-T2 в образе лежала заглушка `cargo-chef` — `COPY src`
  стоял **до** `cargo chef cook`, `cook` затирал исходники заглушками, и сборка
  при этом считалась успешной (`docs/tasks/P8-T2.md`, раздел про дефекты).

Что добавляет `deploy/compose.yaml` (сервис `app`):

| Ключ | Значение | Зачем |
| --- | --- | --- |
| `user` | `1001:1001` | даже если образ случайно соберут с другим `USER`, контейнер запустится от непривилегированного пользователя |
| `read_only` | `true` | корневая файловая система только для чтения: подмена бинарника или запись полезной нагрузки в образ невозможны |
| `tmpfs` | `/tmp:size=16m,mode=1777` | сервису нужен только временный каталог; 16 МБ хватает (аудио идёт потоком в S3, а не через диск) |
| `cap_drop` | `[ALL]` | сервису не нужна ни одна capability (нет `bind` на низкий порт — слушает 8080) |
| `security_opt` | `no-new-privileges:true` | setuid-бинарник внутри образа не поднимет права |
| seccomp | профиль podman по умолчанию (`runtime/default`) | уже строже docker-набора: отрезаны `ptrace`, `mount`, `bpf` и родственные вызовы |

Проверки (ожидаемый вывод — в комментариях):

```bash
podman-compose -f deploy/compose.yaml up -d app
podman inspect deploy_app_1 --format '{{.Config.User}} {{.HostConfig.ReadonlyRootfs}} {{.HostConfig.SecurityOpt}} {{.HostConfig.CapDrop}}'
# 1001:1001 true [no-new-privileges:true] [ALL]
podman exec deploy_app_1 sh -c 'touch /probe 2>&1; touch /tmp/probe && echo tmp-ok'
# touch: cannot touch '/probe': Read-only file system
# tmp-ok
```

**Собственный seccomp-профиль** (`security_opt: seccomp=/etc/planner/seccomp.json`)
— следующий шаг: сначала надо снять фактический набор системных вызовов
(`strace`/`podman --security-opt seccomp=unconfined` + трейс), иначе профиль
сломает работу в проде и будет отключён «на минутку».

**Образ по digest** (требование ТЗ, шаг P8-T2): тег — изменяемая ссылка, digest —
нет. В прод-развёртывании фиксируется digest:

```bash
podman push plansrv:local registry.example/plansrv:0.1.0
podman inspect --format '{{.Digest}}' registry.example/plansrv:0.1.0
# deploy/prod/compose.yaml: image: registry.example/plansrv@sha256:<digest>
```

Прод-compose появится в P9-T1; здесь зафиксировано правило, а локальный стенд
собирает образ из репозитория (`plansrv:local`).

## 2. Сеть и egress

`deploy/firewall.sh` ставит правила nftables (`table inet planner`):

- **вход**: на порт приложения принимаются соединения только из подсетей
  Telegram — `149.154.160.0/20` и `91.108.4.0/22` (адреса вебхуков; IPv6-диапазоны
  `2001:b28:f23d::/48`, `2001:b28:f23f::/48`, `2001:67c:4e8::/48` — тем же
  скриптом, если хост работает по IPv6). Всё остальное на этом порту отбрасывается
  со счётчиком, чтобы попытки сканирования были видны (`nft list ruleset`).
- **выход**: запрещены частные и служебные сети — `10/8`, `172.16/12`,
  `192.168/16`, `100.64/10` (CGNAT; там же живут оверлеи вроде Tailscale),
  `169.254.0.0/16` (в частности `169.254.169.254` — метаданные облака: это
  классическая цель SSRF, оттуда утекают ключи роли инстанса), `fc00::/7`,
  `fe80::/10`. Исходящие в интернет разрешены — сервису нужен `api.telegram.org`
  и S3-совместимое хранилище.

Запуск (нужен root; скрипт идемпотентен):

```bash
sudo ./deploy/firewall.sh --app-port 8080 --dry-run   # показать правила
sudo ./deploy/firewall.sh --app-port 8080             # применить
sudo nft list table inet planner                      # проверить
```

Особенности локального стенда (почему правила не применяются «как есть»):

- PostgreSQL, Redis и MinIO стенда живут в **той же** частной сети, что и
  приложение, — на хосте-стенде правила egress отключены, иначе сервис теряет
  зависимости. Скрипт принимает `--allow-backends 10.89.0.0/16` (podman-сеть
  стенда) и `--allow-proxy 127.0.0.1/32`.
- Если перед приложением стоит обратный прокси, публичный порт закрывается
  полностью: `--app-port` указывает порт **прокси**, а приложение слушает только
  loopback (`BIND_ADDR=127.0.0.1:8080`) и из подсетей Telegram уже ничего не
  принимает напрямую.

## 3. Админ-доступ и аудит

Список операторов задаётся конфигурацией:

```dotenv
ADMIN_TELEGRAM_IDS=123456789,987654321   # несколько операторов
ADMIN_TG_ID=123456789                    # одиночный (чат алертов P6-T1b)
```

Оба значения складываются в один allowlist (`src/admin/mod.rs`,
`Allowlist::from_config`), дубликаты схлопываются. Пустой allowlist — админку не
открывает никто (по умолчанию закрыто).

Маршруты (оба требуют валидный `initData`):

- `GET /api/v1/admin/stats` — агрегаты: пользователи, задачи по статусам,
  очередь (ожидающие, отказные, по видам), число операторов.
- `GET /api/v1/admin/audit` — последние 20 записей `audit_log`
  (действие, раздел, время, **замаскированный** идентификатор).

Каждый запрос оставляет строку в `audit_log`:

| Действие | Когда |
| --- | --- |
| `admin.stats` | оператор прочитал сводку |
| `admin.audit` | оператор прочитал журнал |
| `admin.denied` | **не** оператор обратился к админ-маршруту (запись делается до ответа 403) |

Запись об отказе делается до ответа: если ответить раньше, сбой журнала сделает
попытку доступа бесследной. Адрес источника берётся из `X-Forwarded-For` /
`X-Real-IP`, но только если значение разбирается как IP-адрес — иначе произвольная
строка из заголовка попала бы и в журнал, и в колонку `inet`.

Проверка руками:

```bash
# не оператор: 403 + {"error":{"code":"admin_only"}}
python3 - <<'PY'
import json, os, time, urllib.request, hashlib, hmac, urllib.parse
token = os.environ["TELEGRAM_BOT_TOKEN"]

def init_data(uid: int) -> str:
    user = json.dumps({"id": uid, "first_name": "Тест"}, separators=(",", ":"))
    fields = {"auth_date": str(int(time.time())), "user": user}
    check = "\n".join(f"{k}={v}" for k, v in sorted(fields.items()))
    secret = hmac.new(b"WebAppData", token.encode(), hashlib.sha256).digest()
    fields["hash"] = hmac.new(secret, check.encode(), hashlib.sha256).hexdigest()
    return urllib.parse.urlencode(fields)

request = urllib.request.Request(
    "http://127.0.0.1:8080/api/v1/admin/stats",
    headers={"x-telegram-init-data": init_data(int(os.environ["TG_NOT_ADMIN"]))},
)
try:
    urllib.request.urlopen(request)
except urllib.error.HTTPError as err:
    print(err.code, err.read().decode())   # 403 {"error":{"code":"admin_only",...}}
PY

# след в аудите
psql "$DATABASE_URL" -c \
  "SELECT created_at, user_id, action, entity FROM audit_log WHERE entity = 'admin' ORDER BY id DESC LIMIT 5"
```

## 4. Логи: маскирование персональных данных

Инициализация подписчика (`src/telemetry/mod.rs`) ставит формат
`mask::MaskedFormat`: значения полей с «чувствительными» именами заменяются
псевдонимом **до** записи в поток.

| Поле | Что попадает в лог |
| --- | --- |
| `tg_user_id`, `chat_id` | `u_<10 hex>` — ключевой `sha256`, устойчив в пределах инсталляции |
| `email` | `i***@domain.example` (домен остаётся — нужен для диагностики доставки) |
| `transcript`, `text`, `title` | `[скрыто] (N симв.)` — содержимое не логируется никогда |
| прочие поля | как есть (`request_id`, `path`, `status`, счётчики) |

Соль ключевого хэша — `PII_SALT` (обязательна в проде):

```dotenv
PII_SALT=<32+ случайных байта>
```

Без соли идентификаторы усекаются до последних трёх цифр, и старт пишет
предупреждение: усечение слабее (соседние значения различимы глазом), но лучше,
чем открытый id.

Границы, о которых надо помнить:

- **поля span'ов** печатаются штатным форматёром и маску не проходят
  (в коде это `request_id`, `method`, `path` — персональных данных там нет);
  персональные данные в поля span'ов не класть;
- **внутренний `user_id`** (UUID) не маскируется: это суррогатный ключ, не
  связанный с Telegram-идентификатором без доступа к БД;
- полные идентификаторы не «теряются» — они остаются в БД, доступной только
  сервису. Лог не место для их хранения.

Проверка чистоты лога (тот же grep войдёт в CI картой P8-T3):

```bash
# ни одного 8+ значного числа, ни адреса почты, ни слова «транскрипт: <текст>»
podman logs plansrv:local 2>&1 | grep -nE '[0-9]{8,}|[[:alnum:]._%+-]+@[[:alnum:].-]+' && echo "НАЙДЕНО (плохо)" || echo "чисто"
```

Проверка маскирования испытанием (без стенда не падает — печатает `[пропуск]`):

```bash
cargo test --test pii_mask
```

## 5. Что осталось за картой

- Собственный seccomp-профиль (см. §1) — после снятия фактического набора вызовов.
- Правила egress на уровне podman-сети (`--network` + `internal`) вместо
  хостового nftables — вопрос прод-топологии (P9-T1).
- Проверка «в логах нет ПДн» в CI как обязательный шаг — карта P8-T3.
- SSRF-защита прикладного уровня для адреса календаря пользователя: сейчас
  ограничение сетевое (nftables), в коде проверки частных адресов нет.
