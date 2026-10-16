# Приёмка · Техдолг-2-fix-1 «правки по ревью `t_e3e16f05`»

Карта приёмки `t_79795d03` (роль — приёмщик, третья из трёх). Код не правился.
Судимый HEAD — `3f8823a` ветки `planner/t_230d491e-2-rate-limit-x-forwarded-for` (origin).
Площадка проверки — своя копия дерева в `~/.hermes/profiles/reviewer-remote/cache/scratch/acc-techdolg2`
(`git status --porcelain` по `src/` пуст до и после мутаций).

## ВЕРДИКТ: ПРИНЯТО

Обязательные находки F1–F3 закрыты **поведением** (мои проверки + пять мутаций, каждая из которых
краснит ровно то испытание, которое правку и закрывает). Желательные F4–F6 закрыты, F7 явно
отложена отдельной картой `t_1531522d`. Гейты: `fmt`, `clippy --all-targets`, `test --workspace`,
`test --test ratelimit`, `deny`, `audit` — все зелёные, прежнее не сломано.

Блокирующих находок нет. Есть два замечания без блокировки (см. «Замечания»).

## Среда

- Прошлый ран этой карты умер `ENOSPC` (`No space left on device`): корень был занят на 99 %
  (942 МБ свободно из 77 ГБ). Освобождено 9.9 ГиБ — `cargo clean` в устаревшем приёмочном
  чекауте `~/acc/ba84129` (свой же след прошлых ранов, процессов на нём нет; `git worktree prune`).
  После чистки на корне 11–18 ГБ; прогоны ниже сделаны уже с запасом.
- Redis — `rl-redis` (podman) на `127.0.0.1:6379`, PostgreSQL 18 локально; переменные как в CI
  (`.github/workflows/ci.yml:48-49`): `DATABASE_URL=postgres:///planner?host=/var/run/postgresql&user=planner`,
  `REDIS_URL=redis://127.0.0.1:6379`.

## Находка → правка → моя проверка

| Находка ревью | Что в судимом HEAD | Чем проверено мной | Итог |
| --- | --- | --- | --- |
| **F1** env-список `TRUSTED_PROXY_CIDRS` без `value_delimiter` даёт 0 прокси, доверие молча не включается | `src/config.rs:82-88`: `#[arg(long, env = "TRUSTED_PROXY_CIDRS", default_value = "", value_delimiter = ',')]` | своя проба `f1_env_list_splits_and_enables_trust` (env одной переменной → `["10.0.0.0/8", "127.0.0.1/32"]`, затем живой запрос: субъект = хоп, TTL хопа 300, TTL пира −2) + `f1_repeated_flag_gives_same_list` (повтор флага — тот же список и то же доверие) + мутация M5 | 🟢 |
| **F2** литерал `::ffff:a.b.c.d` получал `/128` и не совпадал даже сам с собой | `ratelimit.rs:73-86`: mapped-адрес сводится к IPv4, префикс пересчитывается (`checked_sub(96)`), `/96` и короче → `None`; `ratelimit.rs:116-129`: отброшенная запись пишется `tracing::warn!` | проба: совпадение с IPv4-пиром и с mapped-пиром (`-2` у пира, 300 у хопа), `/120` = `/24`, `/96` и `/24` над mapped отвергаются и обе записи видны в журнале; сосед по адресу (`::ffff:10.0.0.5` против пира `127.0.0.1`) не доверен; мутация M4 | 🟢 |
| **F3** шапка модуля описывала сверку хопа со списком, которой в коде нет; в отчёте нет литерального примера значения и фразы про Caddy | `ratelimit.rs:11-15` — «Сам хоп со списком доверенных прокси **не сверяется**: список решает только вопрос „доверен ли сокет-пир“»; справка ключа в `config.rs:72-81` — та же модель; `docs/tasks/t_5fc322ef.md` → раздел «Развёртывание»: `TRUSTED_PROXY_CIDRS=172.18.0.0/16` и `10.0.0.0/8,127.0.0.1`, фраза «при Caddy надо выставить подсеть прокси, **иначе лимит считается по адресу прокси**», запрет `0.0.0.0/0` | прочитано; сверено с кодом: `is_trusted` вызывается только для сокет-пира (`ratelimit.rs:192`, единственный вызов в `subject_of`) | 🟢 |
| **F4** не-ASCII байт в заголовке выбрасывал заголовок целиком | `ratelimit.rs:223-228` (XFF) и `:239-244` (`X-Real-IP`): `String::from_utf8_lossy(value.as_bytes())` | проба `f4_non_ascii_hop_keeps_header`: XFF `«10.x.y.z, не-ip»` → субъект всё равно хоп (300 у хопа, −2 у пира); мутация M2 (`to_str()`) краснит это испытание | 🟢 |
| **F5** из нескольких строк заголовка читалась только первая | `ratelimit.rs`: `get_all(...).iter().next_back()` и для XFF, и для `X-Real-IP` | проба `f5_last_header_line_wins_forwarded_for` и `..._real_ip`: две строки одного имени → ключ есть у **последней** (300) и отсутствует у первой (−2); мутация M3 (`.next()`) краснит только это испытание | 🟢 |
| **F6** испытание «крайний правый хоп» было зелёным и при полностью проигнорированном заголовке | правый хоп `1.2.3.4` ≠ адрес пира `10.0.0.5` (`ratelimit.rs:424-436`) | мутация M1 (`forwarded_for_last_hop` всегда `None`): испытание **краснеет** — значит теперь различает чтение заголовка и его отсутствие | 🟢 |
| **F7** развёртывание не документировано (`compose.yaml`, `deploy/README.md`) | файлы не тронуты (карта их и не разрешала), отложено на карту `t_1531522d` («deploy: TRUSTED_PROXY_CIDRS сервису app», `todo`) | сверил состав диффа (deploy/ не входит) и наличие карты-приёмника | 🟢 отложена явно |

## Гейты (мои прогоны, свои числа)

| Команда | Вывод |
| --- | --- |
| `cargo fmt --check` | exit 0 (вывод пуст) |
| `cargo clippy --all-targets -- -D warnings` (после `touch` двух изменённых файлов — реальная перепроверка, строка `Checking plannir`) | exit 0; единственная строка `warning` — future-incompat `proc-macro-error2 v2.0.1` (зависимость, не наш код) |
| `cargo test --workspace` | **наборов 34, pass 469, fail 0**, `ignored` **0**, строк `[пропуск]` — 0, `test result: FAILED` — 0 (числа родителя 469/0 воспроизведены независимо) |
| там же `Running unittests src/lib.rs` | `213 passed; 0 failed`; испытаний модуля `http::middleware::ratelimit::tests` — **20** (на `main` 5), `config::tests` — 10 |
| `cargo test --test ratelimit` (отдельно, живой Redis) | `6 passed; 0 failed` |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok`, exit 0 |
| `cargo audit` | exit 0, `warning: 1 allowed warning found` — RUSTSEC-2026-0173 (`proc-macro-error2 2.0.1`, unmaintained; уже в `deny.toml` `ignore`) |

## Своя проба (независимо от испытаний исполнителя)

Черновик `tests/zz_acc_techdolg2.rs` (в коммит не попадал и удалён после прогона): поднимает
настоящий axum-сервер на loopback, ходит сырыми байтами (умеет не-ASCII и две строки одного
заголовка) и читает субъект лимита по ключу `rl:anon:{ip}:api` в живом Redis:

```
cargo test --test zz_acc_techdolg2 -- --test-threads=1 --nocapture
test result: ok. 13 passed; 0 failed; 0 ignored
```

Ключевые строки:

```
F1 env-список: ["10.0.0.0/8", "127.0.0.1/32"]
F1 повтор флага: статус 200; TTL ключа хопа rl:anon:10.67.132.11:api=300; TTL ключа пира rl:anon:127.0.0.1:api=-2
F2 mapped-литерал против IPv4-пира: TTL ключа хопа ...=300; TTL ключа пира ...=-2
F2 mapped-литерал против mapped-пира ([::]-слушатель): TTL ключа хопа ...=300
F2 префикс /120 над mapped: TTL ключа хопа ...=300
F2 /96 над mapped: TTL ключа хопа ...=-2; TTL ключа пира ...=300
F2 /24 над mapped: TTL ключа хопа ...=-2; TTL ключа пира ...=300
F2 журнал: отброшенные записи видны
F2 сосед по mapped-литералу не доверен: TTL ключа хопа ...=-2; TTL ключа пира ...=300
пустой список: TTL ключа хопа ...=-2; TTL ключа пира rl:anon:127.0.0.1:api=300
F4 не-ASCII хоп: TTL ключа хопа ...=300; TTL ключа пира ...=-2
F5 две строки XFF: TTL последней 300, первой -2
F5 две строки X-Real-IP: TTL последней 300, первой -2
F6 хоп ≠ пир: TTL ключа хопа ...=300; TTL ключа пира ...=-2
нормализация хопа: TTL 10.48.134.197=300, TTL ::ffff:10.48.134.197=-2
```

`-2` — ключа нет (Redis `TTL` для отсутствующего ключа), `300` — ключ есть со сроком окна `api`.
Последняя строка — бонус: mapped-**хоп** тоже нормализуется в IPv4-субъект.

## Мутации: испытания действительно различают регресс

Черновик `acc-mutants.py` возвращал судимый код к состоянию «до правки» и смотрел, что краснеет
(`git checkout -- src/` после каждой; состояние `src/` восстановлено, `git status --porcelain` пуст):

| Мутация | Красных | Кто именно |
| --- | --- | --- |
| M1 · `forwarded_for_last_hop` всегда `None` (F6) | 6 | `trusted_proxy_uses_rightmost_hop`, `forwarded_for_survives_non_ascii_hop`, `forwarded_for_takes_last_header_line`, оба `mapped_proxy_literal_*`, `trusted_proxy_in_ipv6_subnet` |
| M2 · `to_str()` вместо байтового чтения (F4) | 2 | `forwarded_for_survives_non_ascii_hop`, `forwarded_for_takes_last_header_line` |
| M3 · `.next()` вместо `.next_back()` (F5) | 1 | `forwarded_for_takes_last_header_line` |
| M4 · mapped-литерал не сводится к IPv4 (F2) | 4 | `mapped_proxy_literal_matches_itself_and_ipv4_peer`, `mapped_proxy_literal_keeps_ipv4_prefix`, `v4_mapped_uses_ipv4_mask_bits`, `proxy_literals_parse_including_prefix_and_ipv6` |
| M5 · у ключа нет `value_delimiter` (F1) | 1 | `config::tests::trusted_proxy_cidrs_split_by_comma_and_repeat_flag` |

## Состав диффа и запреты

`git diff --name-status ba84129 3f8823a`:

```
A  docs/tasks/t_5fc322ef.md
M  src/config.rs
M  src/http/middleware/ratelimit.rs
```

- Список **уже** разрешённого картой (`src/config.rs`, `src/http/middleware/ratelimit.rs`,
  `tests/ratelimit.rs`, `docs/tasks/<ID>.md`) — расширения сверх него нет; `tests/ratelimit.rs`
  в этом раунде не тронут вовсе.
- `Cargo.toml` / `Cargo.lock` — не тронуты (новых зависимостей нет).
- `deploy/` — не тронут (F7 отложена картой `t_1531522d`).
- Черновик пробы приёмщика в коммиты не попадал: `git ls-tree -r --name-only 3f8823a | grep zz_acc` → пусто.
- `#[ignore]` в диффе нет; `unwrap()`/`expect()` встречаются только внутри `mod tests`.

## Замечания (без блокировки)

1. **Документ-комментарий прилип не к тому испытанию** — `src/config.rs:395-402`. Комментарий
   «Приёмка карты: переменная `BIND_ADDR`…» относится к
   `static_dir_defaults_to_web_dist_and_reads_override` (на `ba84129` он стоял прямо перед ним),
   а новое испытание `trusted_proxy_cidrs_split_by_comma_and_repeat_flag` вставлено **между**
   комментарием и его `#[test]`. Теперь комментарий описывает чужое испытание, а `static_dir…`
   осталось без описания. Компиляцию и гейты не ломает (поэтому не блокирую) — правка на одну
   перестановку абзаца.
2. **Ссылка на отсутствующий в ветке файл** — `docs/tasks/t_5fc322ef.md` ссылается на
   `docs/reviews/techdolg-2-review.md` как на «полный текст» ревью, но этого файла нет ни в
   судимом HEAD, ни в `main`: он живёт в коммите `ede0d8e` ветки `planner/t_e3e16f05-2`
   (карта ревью `t_e3e16f05` не слита). После мержа ветки правок в `main` ссылка будет битой до
   мержа ветки ревью — стоит слить отчёт-ревью раньше либо сослаться на карту.

## Чего не проверял

- **Сквозной путь через Caddy** (env → процесс контейнера → живой 429 за подделкой заголовка):
  контейнер `caddy` — опциональный профиль `deploy/compose.yaml`, поднимать стенд в бюджет приёмки
  не закладывал; ровно это и закрывает отложенная карта `t_1531522d`.
- **CI на self-hosted раннере** (`~/actions-runner`, после перезагрузки хоста поднимается вручную) —
  не запускал; числа полного воркспейса получены локальным `cargo test --workspace` на той же
  площадке и с теми же переменными, что в джобе `test`.
- Поведение самого Caddy (дописывает хоп в значение или добавляет строку заголовка) — остаётся
  допущением ревью; после правки F5 обе формы безопасны, что и проверено моей пробой на сырых
  байтах.

## Как воспроизвести

```bash
git worktree add --detach <путь> 3f8823a
cd <путь>
export DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=planner' \
       REDIS_URL='redis://127.0.0.1:6379'
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --workspace
cargo test --test ratelimit
cargo deny check && cargo audit
# своя проба приёмщика (черновик): tests/zz_acc_techdolg2.rs из вложения к карте,
# затем `cargo test --test zz_acc_techdolg2 -- --test-threads=1 --nocapture`, файл удалить
```

Артефакты прогонов на площадке приёмки:
`~/.hermes/profiles/reviewer-remote/cache/scratch/{acc-test.log,acc-probe.log,acc-mutants.log,acc-clippy2.log,acc-rl.log}`,
черновики `zz_acc_techdolg2.rs` и `acc-mutants.py` — там же (в репозиторий не коммитятся).

Долговременные копии черновиков (переживут чистку площадки):
`~/.hermes/kanban/boards/planner/attachments/t_79795d03/t_79795d03-probe-zz_acc_techdolg2.rs`
(21947 байт, `sha256 d232524fde815fb7b026cded4ec06b5b3af85ac49139944fe440a84be579b7d6`) и
`t_79795d03-mutants.py` (4190 байт, `sha256 97857c7c27461d54baa5a305a614967e7ebb82f923aa94c347e00af005db43c6`).
