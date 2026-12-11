# Планир 0.3.5 — каркас: без отладочной статус-строки

0.3.5 — релиз поверх v0.3.4: уборка отладочной статус-строки из каркаса Mini App
(экраны показывают свои заголовки, диагностика — `globalThis.plannir.diag`).

## Что вошло (сборка из `v0.3.4..HEAD`)

**0.3.0-9 · Убрать отладочную статус-строку из каркаса (t_aa027afb)**
- `index.html`: удалены `<h1>Планир</h1>` и `<p id="app-status">` (дубликат/дебаг — у каждого экрана свой заголовок).
- `tma.js`: диагностика — `globalThis.plannir.diag` + `console.debug` (dev), без записи в DOM; критические состояния отрисовывает `errorBlock` из `states.js`.
- `calendar/index.js`: добавлен заголовок `<h2>Календарь</h2>`.
- `styles.css`: удалены стили `#app-status`.
- `CSP.md`: уточнена ссылка на `textContent`.
- Новый тест `tma-shell.test.js` (5 тестов).
- `docs/tasks/0.3.5.md` — отчёт (51 строчка).

## Проверка

- CI на `main` @ 785542e — зелёный: CI `main` success (16:37:38, id 48827072331) и Security `main` success (16:37:38, id 48827072298);
- 8/8 CI-джоб зелёные: fmt, deny, web, clippy, audit, test, build-release, stand (handoff t_385cc185); 2/2 Security джоба green;
- `cargo test --workspace` 538 passed / 0 failed (handoff t_385cc185); `npm test` 238 passed / 0 failed; `npm run build` exit 0 (html 1.35 kB / css 18.91 kB / js 129.25 kB);
- В собранном `dist/index.html` нет `#app-status`, `grep app-status` по `web/` пуст (только test-строки); `globalThis.plannir={diag:a}` присутствует в бандле;
- `cargo deny` ok (advisories/bans/licenses/sources);
- джоб «Стенд / k6 500 RPS / restore drill» в прогоне НЕ выполнялся (skipped, green run, not executed);
- CI Release по тегу `v0.3.5` — см. финал релиза.

## Раскатка

Образ публикуется автоматически (`release.yml` → `publish-image`). Развёртывание на прод-хост — вручную, по `docs/ops/deploy.md` §4. Откат — предыдущий digest (v0.3.4).
