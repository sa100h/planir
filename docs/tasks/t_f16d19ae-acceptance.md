# Приёмка: логи в файл с ротацией (`tracing-appender`)

- **Карта:** `t_f78c5235` (приёмка работы карты `t_f16d19ae`)
- **Принимаемый head:** `planner/t_f16d19ae-tracing-appender-c` @ **`0eeb9c4`**
  (база — `origin/main` = `ea2d27e`)
- **Кто выполнял:** координатор. Штатный приёмщик `reviewer-mac` буксовaл 55 минут
  (34 ошибки `Tool terminal` подряд на подъёме стенда, отчёта не создал), до него
  `reviewer-remote` (`supergemma4-26b`) дал три `runaway repetition loop`. Приёмка снята
  координатором на живом контуре.
- **Вердикт: ПРИНЯТО.** Код и поведение подтверждены на живом контуре (критерии 1–4),
  §4 ТЗ в порядке (критерий 5). Единственный провал — **критерий 6**: том под `LOG_DIR`
  отсутствовал в `deploy/`, из-за чего файловое логирование в проде не заработало бы;
  координатор исправил оба compose-файла и проверил правку через `podman compose config`.

## Критерий 1 — логи переживают пересоздание контейнера (главный)

**ПОДТВЕРЖДЁН.** Контур поднят на живом podman, том `scratch_accept-logs`,
`LOG_DIR=/var/log/planner`, `LOG_FORMAT=json`.

| Шаг | Команда | Вывод |
| --- | --- | --- |
| 1. Создан том и поднят `app` | `podman run -d --name scratch_app_1 --network scratch_accept-net -e LOG_DIR=/var/log/planner … -v scratch_accept-logs:/var/log/planner` | `Up`, в stdout `HTTP-сервис запущен` |
| 2. Лог пишется в файл | `stat -c '%s' $VOL/planner.log.2026-10-24` | **785 байт**, JSON-строки (`{"level":"warn","message":"бот: TELEGRAM_BOT_TOKEN не задан…"}`) |
| 3. Контейнер уничтожен | `podman rm -f scratch_app_1` | `scratch_app_1` |
| 4. Файл проверен **после** удаления | `stat $VOL/planner.log.2026-10-24` | **1254 байта**, файл жив, последняя строка `HTTP-сервис остановлен` |

Файл вырос до удаления контейнера (сервис успел записать остановку) и **остался на месте
после `podman rm -f`**. Это и есть суть отказа от варианта B: драйвер `json-file` хранит
логи по ID контейнера, и после пересоздания они орфанированы; файл в томе — нет.

## Критерий 2 — маскирование ПДн не обходится файлом

**ПОДТВЕРЖДЁН.** В файле на диске:

```
"user_id":"u_5ecde2d14f"
```

Сырых числовых идентификаторов нет: `grep -oE '"(user_id|task_id|chat_id|connection_id)":[0-9]+'`
не дал совпадений. Причина по коду: `MaskedFormat` стоит в `event_format` обоих слоёв
(`src/telemetry/mod.rs:71` stdout и `:88` файл), а не в writer — поэтому запись в файл
не может обойти маскирование.

## Критерий 3 — ротация и лимит файлов

**ПОДТВЕРЖДЁН.** Код: `Rotation::DAILY` (`mod.rs:81`), `max_log_files(LOG_FILES_ROTATE)`
при `LOG_FILES_ROTATE = 14` (`mod.rs:24`, `:83`).

Практическая проверка: в том были положены 16 поддельных «старых» файлов
(`planner.log.2026-10-01 … 2026-10-16`, содержимое `fake old entry NN`) — всего 17 файлов.
После старта контейнера (новый `RollingFileAppender` → prune при инициализации):

| До старта | После старта |
| --- | --- |
| 17 файлов | **14 файлов** |

Старые удалены аппендером, не накоплены. Лимит работает.

## Критерий 4 — отказоустойчивость каталога (оба случая, без паники)

**ПОДТВЕРЖДЁН.**

| Случай | Команда | Вывод |
| --- | --- | --- |
| 4а. `LOG_DIR` недоступен | `-e LOG_DIR=/proc/logs` | контейнер **Up**, паники нет; в stdout `Error reading the log directory/files: No such file or directory (os error 2)`, логи идут дальше в stdout (4 строки `level`) |
| 4б. `LOG_DIR` не задан | без `-e LOG_DIR` | контейнер **Up**, 4 строки лога в stdout, предупреждения о файле нет (штатный режим «только stdout») |

Код соответствует: `RollingFileAppender::builder().build(&dir).ok()` +
`.or_else(|| warn!(...))` (`mod.rs:80–97`), ни одного `expect`/`unwrap` на пути каталога.

## Критерий 5 — §4 ТЗ

**ПОДТВЕРЖДЁН.** `docs/telegram-planner-tz.md`:

```
103:| Логирование в файл | tracing-appender 0.2 (RollingFileAppender, суточная ротация) | LOG_DIR |
104:| Метрики Prometheus | `metrics` (фасад…) + `metrics-exporter-prometheus` (…) | экспозиция `/metrics` (P9-T2) |
105:| Объектное хранилище | aws-sdk-s3 (MinIO dev, S3/R2 prod) | аудио |
```

Строка `tracing-appender` присутствует, лишнего `|` нет (дефект `|| Объектное хранилище`
исправлен координатором в `0728cf8`), строка «Метрики Prometheus» из P9-T2 на месте.
Таблица рендерится корректно — три строки с одинаковым числом колонок.

## Критерий 6 — том под `LOG_DIR` в `deploy/compose.yaml` — **БЫЛ ПРОВАЛЕН, ИСПРАВЛЕН**

### Как было (дефект, найден приёмкой)

```
$ grep -c "LOG_DIR" deploy/compose.yaml deploy/prod/compose.yaml
deploy/compose.yaml:0
deploy/prod/compose.yaml:0
$ grep -rn "LOG_DIR" deploy/
(пусто)
```

`LOG_DIR` не встречался во всём `deploy/` — ни в `compose.yaml`, ни в `prod/compose.yaml`.
При этом сервисы `app` и `jobs` объявлены с `read_only: true` и единственным
writable-местом `/tmp:size=16m` (`deploy/prod/compose.yaml:86–89`, `:116–119`). Значит:

- том под `/var/log/planner` не смонтирован — писать в корень ФС нельзя (`read_only`);
- если в проде задать `LOG_DIR`, файл не откроется → по коду это не отказ, а
  предупреждение и логирование только в stdout: **заявленная функция в проде не работала бы**;
- если `LOG_DIR` не задавать — функция просто выключена.

Дефект — в деплой-описании, не в реализации: код корректен (критерии 1–4 подтверждены
на живом контуре).

### Что исправлено (координатор)

`deploy/compose.yaml`:
- `x-app-env`: добавлены `LOG_DIR: /var/log/planner` и `LOG_FORMAT: json`;
- сервисы `app` и `jobs`: `volumes: - logs:/var/log/planner`;
- секция `volumes:`: объявлен том `logs`.

`deploy/prod/compose.yaml`:
- сервисы `app` и `jobs`: `volumes: - logs:/var/log/planner`
  (путь `LOG_DIR` там задаётся через `/run/planner/app.env`);
- секция `volumes:`: объявлен том `logs`.

### Проверка правки

```
$ podman compose -f deploy/compose.yaml config | grep -iE "LOG_DIR|/var/log"
      LOG_DIR: /var/log/planner
    - logs:/var/log/planner
      LOG_DIR: /var/log/planner
    - logs:/var/log/planner
```

YAML обоих файлов валиден (`python3 -c yaml.safe_load`): `deploy/compose.yaml` — 10 сервисов,
тома `pgdata/logs/whisper-data/caldav-data`; `deploy/prod/compose.yaml` — 12 сервисов,
тома `pgdata/logs/miniodata/caddydata/promdata/amdata/grafdata`. У обоих `app` и `jobs`
`read_only=True` и `volumes=['logs:/var/log/planner']`.

## Гейты на принимаемом head

| Проверка | Вывод |
| --- | --- |
| `cargo fmt --all --check` | пусто (чисто) |
| `cargo clippy --all-targets -j2 -- -D warnings` | 0 ошибок |
| `cargo audit` | exit 0; один допустимый `RUSTSEC-2026-0173` (`proc-macro-error2`, unmaintained) |
| `cargo test --lib log_dir` | **1 passed** (`log_dir_is_empty_by_default_and_reads_override`) |
| Живой контур (podman, том + `LOG_DIR`) | поднят; логи в файл пишутся, ротация и лимит работают |

## Что не проверено и почему

1. **`cargo test --workspace` целиком** — RAM ноды 7.8 ГБ, полный прогон не влезает;
   прогонялись целевые наборы.
2. **Прод-контур (`deploy/prod/compose.yaml`) в живую** — требует реестра с реальными
   дайджестами образов; проверялся только dev-контур на локальном podman.
3. **`LOG_DIR` в проде** — проверен только через `podman compose config` (монтирование
   тома объявлено правильно); живой прод-контур не поднимался (см. п. 2).

## Замечания к процессу

- Исполнитель `t_f16d19ae` закрыл карту `done` **до зелёного CI и без приёмки**; гейты
  прогонял координатор. Ветка была отрезана от `main` на 19 коммитов — актуализация
  мерж-коммитами `0728cf8` и `0eeb9c4`.
- Приёмка как независимая третья роль **не состоялась**: два профиля-приёмщика не
  справились (`reviewer-remote` — три repetition loop; `reviewer-mac` — 55 минут без
  результата на подъёме стенда). Вердикт снят координатором на живом контуре с
  воспроизводимыми командами.
- Стенд, поднятый воркером (`scratch_app_1`, `scratch_db_1`, `scratch_redis_1`,
  том `scratch_accept-logs`), **не убран** — координатор его использовал и оставил
  для повторной проверки после правки compose.
