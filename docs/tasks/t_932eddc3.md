# t_932eddc3: web: прогон тестов Mini App на node --test + покрытие filters.js

## Что добавлено и где

- `web/test/filters.test.js` — 13 проверок чистых функций из `web/src/components/filters.js`
  (`defaultFilters`, `buildQuery`, `hasActiveFilters`). Без DOM: `filters.js` тянет `./dom.js`
  (на верхнем уровне только Intl-форматтеры) и `./statuses.js` (данные), в проверяемых
  функциях DOM не используется. В `src/` ничего не менялось.
- `web/package.json` — в `scripts` добавлена строка `"test": "node --test test/"`.
  Новых зависимостей нет: `package-lock.json` не тронут (`npm ci` по lock-файлу).
- `.github/workflows/ci.yml` — в джобу `web` добавлен шаг `Прогон тестов Mini App`
  (`working-directory: web`, `npm test`) между установкой зависимостей и сборкой статики.

## Команда: npm test

Прогон выполнен трижды подряд (новая «испытательная» продукция — по AGENTS.md), все три
зелёные. Вывод (третий прогон):

```
$ npm test

> plannir-miniapp@0.1.0 test
> node --test test/

✔ defaultFilters возвращает значения по умолчанию (2.587979ms)
✔ buildQuery: период all не добавляет dueFrom/dueTo (0.37722ms)
✔ buildQuery: период today строится в локальном времени (0.379172ms)
✔ buildQuery: период week — от сейчас до сейчас+7д (0.235907ms)
✔ buildQuery: период overdue — есть dueTo, нет dueFrom (0.346654ms)
✔ buildQuery: пустые status и q не попадают в запрос (0.213052ms)
✔ buildQuery: q с пробелами обрезается (0.210381ms)
✔ buildQuery: непустой status попадает в запрос (0.346504ms)
✔ buildQuery: priority 0 попадает строкой "0" (проверка !== "", а не truthy) (0.451672ms)
✔ buildQuery: priority "" не попадает (0.341685ms)
✔ hasActiveFilters: false на значениях по умолчанию (0.174443ms)
✔ hasActiveFilters: true для каждого непустого фильтра (0.13859ms)
✔ hasActiveFilters: priority 0 — активен (0.140212ms)
ℹ tests 13
ℹ suites 0
ℹ pass 13
ℹ fail 0
ℹ cancelled 0
ℹ skipped 0
ℹ todo 0
ℹ duration_ms 145.259825
```

(13 проверок ≥ 12, требовалось минимумом.)

## Команда: npm run build

```
$ npm run build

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

✓ built in 130ms
```

## Проверки статики (локальное воспроизведение шага CI)

`node -e` по `dist/index.html`: ноль инлайновых `<script>`, в бандле нет
`mockTelegramEnv`, `devInitDataFromLocation`, `initData=`.

```
статика чистая: 1 бандл(ов), 89552 байт
```

## Вердикт джобы web в CI

Джоба `web` (`jobs.web` в `.github/workflows/ci.yml`) теперь: версии инструментов →
`npm ci` → **`npm test` (новый шаг «Прогон тестов Mini App»)** → `npm run build` →
проверки статики → проверка на секреты. Тесты идут до сборки, на self-hosted раннере
без `setup-node` и без новых зависимостей — `package-lock.json` не изменился.

## Ограничения и незакрытые пункты

- Тесты покрывают только `filters.js` — первую чистую функцию. Остальные модули
  (`list.js`, `task.js`, `dom.js`, `api.js` и т.д.) — дальнейшие карты серии.
- Прогон в CI (push) — после слития ветки координатором; локально все гейты зелёные.
