# Планир 0.4.10 — iCloud CalDAV discovery: подключение по Apple ID и паролю приложения

0.4.10 — подключение к iCloud Calendar по Apple ID и паролю приложения: вместо прямого
`https://caldav.icloud.com/tasks/` планер сам находит коллекцию CalDAV (RFC 4791 / RFC 6764),
выбирает подходящий календарь и ходит в него напрямую.

## Что вошло (`v0.4.9..HEAD`)

- **`src/calendar/caldav.rs`** — discovery-цепочка:
  `PROPFIND` (`Depth: 0`) на `base_url` (fallback `/.well-known/caldav`) с
  `<D:current-user-principal/>` → `PROPFIND` на principal с `<C:calendar-home-set/>` →
  `PROPFIND` (`Depth: 1`) на calendar-home-set (абсолютный URL, может указывать на другой
  хост/партицию iCloud) с `<D:displayname/>` и `<D:resourcetype/>`.
- **Выбор коллекции**: служебные (`/inbox/`, `/notification/`, `/outbox/`, корневой
  `calendars/` без UUID) отбрасываются; предпочтение «Планир»/«Tasks»/«Календарь»
  (без учёта регистра), иначе первый рабочий календарь.
- **`resolve_collection()`**: сначала прямой `PROPFIND` на `<base_url>/<folder>/`
  (обратная совместимость с Radicale и стендом) — при успехе возвращает прямой URL;
  при 404 — для явного `folder` сначала `MKCALENDAR`, затем discovery (iCloud); для
  пустого/`/tasks` — сначала discovery, затем `MKCALENDAR`.
- Все сетевые операции (`connect`/`put`/`list`/`pull`/`delete`) резолвят URL коллекции
  через `resolve_collection()` и ходят в найденный хост/путь.

Секреты (Apple ID / пароли приложения) не выводятся в логи и отчёты.

## Проверка

- Локально: `cargo fmt --check` ✓; `cargo clippy --all-targets -- -D warnings` ✓;
  `cargo test --workspace` ✓ (0 failed).
- CI на коммите релиза — ниже после пуша.
