# t_f2acf617 — тесты чистых помощников dom.js (formatDue/formatFull/isOverdue)

Дата: 2026-10-13. Ветка: `planner/t_f2acf617-web-dom.js-formatdue-formatfull-isoverdu`.

## Что сделано

- `git merge --no-edit origin/main` — в ветку карты влит результат родителя
  (t_932eddc3): `web/package.json` со скриптом `test: node --test test/`,
  `web/test/filters.test.js`, шаг «Прогон тестов Mini App» в CI.
- Новый файл `web/test/dom.test.js` — 12 проверок **чистых** функций
  `formatDue`, `formatFull`, `isOverdue` из `web/src/components/dom.js`.
- `src/` не менялся, новых зависимостей нет, `package-lock.json` не тронут
  (`npm ci --prefer-offline`: 34 пакета по lock-файлу).

## Список проверок (что проверяется и почему ожидание именно такое)

Все даты строятся в локальном времени: `new Date(2026, 9, 12, 18, 0).toISOString()`.
`formatDue` решает «это полночь?» по локальным часам (`date.getHours() === 0`),
поэтому UTC-метки дают разный результат на разных хостах — такие ожидания
в тест не зашивают.

Ожидаемые строки — **литералы**, снятые фактическим прогоном (см. «Как снимались
ожидаемые строки» ниже). Считать ожидание тем же `Intl` внутри теста нельзя:
проверка стала бы пустой (тест сравнивал бы формулу с самой собой) и не поймал
бы ни регрессии в фразировании, ни дрейфа ICU.

| # | Проверка | Ожидание |
|---|----------|----------|
| 1 | `formatDue(null)` и `formatDue('')` | `''` (код: `if (!iso) return ''`) |
| 2 | `formatDue('не дата')` | `''` (`new Date('не дата')` → NaN) |
| 3 | `formatDue` на локальной полночь (`new Date(2026,9,12,0,0)`) | `'12 окт.'` — только дата, без времени (ветка `sameMidnight`) |
| 4 | `formatDue` на 18:00 (`new Date(2026,9,12,18,0)`) | `'12 окт., 18:00'` — дата и время |
| 5 | `formatFull` на валидной метке 18:00 | `'12.10.2026 18:00'` |
| 6 | `formatFull(null)` и `formatFull('не дата')` | `''` |
| 7 | `isOverdue({ dueAt: вчерашняя метка, status: 'todo' }, now)` | `true` |
| 8 | `isOverdue` с `status: 'done'` и `status: 'canceled'` (срок в прошлом) | `false` (закрытые задачи не просрочены) |
| 9 | `isOverdue` со сроком в будущем | `false` |
| 10 | `isOverdue({ dueAt: null, … })` и отсутствие поля `dueAt` | `false` (`!task?.dueAt`) |
| 11 | `isOverdue({ dueAt: 'не дата', … })` | `false` (NaN-метка не считается прошедшим) |
| 12 | граница: `dueAt` ровно равно `now` | `false` (в коде строгое `<`) |

## Как снимались ожидаемые строки

Пробный скрипт (scratch: `probe-dom.mjs`, не попадает в репозиторий):

```bash
cd web
npm ci --prefer-offline
node <path-to-scratch>/probe-dom.mjs
```

Пробник импортирует `../src/components/dom.js` и печатает `formatDue`/`formatFull`
на тех же метках, что и тест. Фактический вывод на этой машине (часовой пояс
хоста UTC):

```
{"d18":"2026-10-12T18:00:00.000Z","d0":"2026-10-12T00:00:00.000Z","past":"2026-10-12T10:00:00.000Z","future":"2027-01-01T09:00:00.000Z"}
formatDue(18:00)  = "12 окт., 18:00"
formatDue(00:00)  = "12 окт."
formatFull(18:00) = "12.10.2026 18:00"
formatFull(00:00) = "12.10.2026 00:00"
isOverdue past todo  = true
tz = UTC
```

Эти значения вставлены в `web/test/dom.test.js` как литералы.

## Команды и вывод

### npm test (полный, один прогон)

```
> plannir-miniapp@0.1.0 test
> node --test test/

✔ formatDue: null и пустая строка — пустая строка (6.043552ms)
✔ formatDue: неразбранная строка — пустая строка (0.234624ms)
✔ formatDue: локальная полночь — только дата, без времени (0.347956ms)
✔ formatDue: 18:00 — дата и время (0.181975ms)
✔ formatFull: валидная метка — дата и время (0.33803ms)
✔ formatFull: null и невалидная строка — пустая строка (0.150006ms)
✔ isOverdue: срок в прошлом, status todo — true (0.216547ms)
✔ isOverdue: status done и canceled — false (0.140272ms)
✔ isOverdue: срок в будущем — false (0.277179ms)
✔ isOverdue: dueAt null и отсутствие поля dueAt — false (0.400795ms)
✔ isOverdue: неразбранная строка dueAt — false (0.211188ms)
✔ isOverdue: граница — dueAt равно now → false (строгий < в коде) (0.197228ms)
✔ defaultFilters возвращает значения по умолчанию (2.071857ms)
✔ buildQuery: период all не добавляет dueFrom/dueTo (0.39737ms)
✔ buildQuery: период today строится в локальном времени (0.31146ms)
✔ buildQuery: период week — от сейчас до сейчас+7д (0.210547ms)
✔ buildQuery: период overdue — есть dueTo, нет dueFrom (0.236998ms)
✔ buildQuery: пустые status и q не попадают в запрос (0.188095ms)
✔ buildQuery: q с пробелами обрезается (0.128754ms)
✔ buildQuery: непустой status попадает в запрос (0.227183ms)
✔ buildQuery: priority 0 попадает строкой "0" (проверка !== "", а не truthy) (0.301385ms)
✔ buildQuery: priority "" не попадает (0.350951ms)
✔ hasActiveFilters: false на значениях по умолчанию (0.486333ms)
✔ hasActiveFilters: true для каждого непустого фильтра (0.191508ms)
✔ hasActiveFilters: priority 0 — активен (0.156886ms)
ℹ tests 25
ℹ suites 0
ℹ pass 25
ℹ fail 0
ℹ cancelled 0
ℹ skipped 0
ℹ todo 0
ℹ duration_ms 132.723127
```

Прогон второго и третьего раза (проверка на флейк/зависимость от порядка):
`tests 25 / pass 25 / fail 0` оба раза.

### npm run build

```
> plannir-miniapp@0.1.0 build
> vite build

vite v8.3.4 building client environment for production...
transforming...
✓ 155 modules transformed.
rendering chunks...
computing gzip size...
dist/index.html                  1.41 kB │ gzip:  0.84 kB
dist/assets/index-BNn6JcAe.css   4.69 kB │ gzip:  1.49 kB
dist/assets/index-Bn7owqig.js   92.91 kB │ gzip: 27.95 kB

✓ built in 164ms
```

## Ограничения / незакрытые

- `el`, `clear`, `mount` не покрыты (нужен DOM; по ТЗ карты — отдельная задача).
- Ожидаемые строки зависят от версии ICU в Node/CI-хосте; если CI с другим
  ICU даст иную фразировку — тест покажет дифф, который осознанно правится
  (литералы — именно для того, чтобы дрейф был виден).
