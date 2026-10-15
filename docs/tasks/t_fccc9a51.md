# t_fccc9a51 · P7-T4c-2-fix — форма подключения: reload, показ state.error, тест calendar.test.js

**Статус: сделано.** Ветка `planner/t_fccc9a51-p7-t4c-2-fix-reload-state.error-calendar`,
`HEAD == origin/…` (код и отчёт запушены, `git status -sb` не показывает `ahead`).

## Что сделано

Полная правка `web/src/screens/calendar/index.js` + `web/test/calendar.test.js` по двум
вердиктам по карте `t_41c3a990` (P7-T4c-2): блокирующему ревью `t_f39c53e5` и приёмке.
Все шесть находок закрыты.

1. **Блокирующая находка (`await reload()` вне области видимости).** `reload` — метод
   возвращаемого объекта, а не замыкания `connect()`, поэтому голое `reload()` давало
   `ReferenceError` и список не перечитывался. В успешном пути `await load()` —
   внутренний вызов, сам делающий единый `render()`.
2. **Текст отказа виден всегда (reвью 4a).** `state.connectError` — нормализованный объект
   `{ message: connectMessage(error), needsReauth }`, а не сырое значение: `if
   (state.connectError)` истинен даже при `Promise.reject(undefined)`. В `connectMessage`
   разсортировано через `||`, не `??`: отказ с пустым `message` (422/409/401 с пустым
   телом) иначе давал пустую строку → молчащую форму.
3. **401 → подсказка повторного входа** (`userMessage = 'Вход устарел'` →
   «Откройте Mini App заново — вход устарел»), рисуется отдельной строкой только при
   `needsReauth`. 422/409 не трогаем.
4. **Ошибка повторной загрузки над непустым списком** (`reвью 5`): `renderList` рисует
   `errorBlock` **в дополнение** к списку (`tail.unshift(errorBlock(…), list)` по образцу
   `screens/backlog/index.js:162-164`), список не прячется ошибкой.
5. **Флаг `connecting` + disabled кнопка** снимаются до отрисовки, в успехе — через `load()`.
6. **Испытание `web/test/calendar.test.js`** покрывает: (а) тело запроса `{provider,
   baseUrl, username, secret}`; (б) 201 → второй `list()` после подключения; (в) текст
   отказа 422/401/`undefined`; (г) reload-ошибка сверху списка; (д) три состояния списка.

## Команды и вывод (все проганы на рабочей ноде, диск свободен)

```
$ cd web && node --test test/calendar.test.js
ℹ tests 7   ℹ pass 7   ℹ fail 0   exit=0

$ cd web && node --test
ℹ tests 45   ℹ pass 45   ℹ fail 0   exit=0

$ cd web && npm run build
✓ 157 modules transformed.
✓ built in 253ms
```

Приёмка ревью (проверки `probe-t4c2-form.mjs` / `probe-t4c2-regress.mjs` из
`~/.hermes/profiles/reviewer-remote/cache/scratch`, против рабочей копии):

```
$ node probe-t4c2-form.mjs        # форма подключения
итог: все проверки пройдены (проверок 68)   ← эталон 67/68, моя версия 68/68

$ node probe-t4c2-regress.mjs      # регрессия T4c-1
итог: все проверки пройдены (проверок 28)   ← 28/28
```

## Мутации: испытание ловит дефекты

Мутации — в рабочей копии `web/src/screens/calendar/index.js`, прогон
`npm --prefix web test` до/после; откат `git checkout -- web/src/screens/calendar/index.js`.

| Мутация (форма дефекта) | Место | Испытания |
|---|---|---|
| `secret: state.secret` → `password: state.secret` | `index.js:83` | 7 → 6, падает «подключение шлёт тело ровно …» |
| `await load()` → `await reload()` **в успешном пути `connect()`** (форма дефекта 1) | `index.js:109` | 7 → 5, `ReferenceError: reload is not defined`; падают «подключение шлёт тело…» и «после 201 список перезагружается…» |
| `state.connectError = {…}` → `state.connectError = error` (форма дефекта 3) | `index.js:98-101` | **после правки находки 1 ревью `t_846ef88a`: 45 → 44**, падает «отказ без значения (undefined) не оставляет форму молчащей», `exit=1`. До правки — 45 → 45 (ложная зелень, измерено ревьюером) |
| `if (state.error)` → `if (state.error && state.calendars.length === 0)` (форма находки 5) | `index.js:125` | 7 → 6, падает «ошибка reload поверх непустого списка…» |
| `needsReauth: Boolean(error?.needsReauth)` → `false` | `index.js:100` | 7 → 6, падает «отказ 401 показывает подсказку повторного входа» |

Первые две строки — из этого рана; три нижних добавлены при правке по вердикту ревью
`t_846ef88a` (в прежней редакции отчёта мутация «дефекта 1» была описана внутри метода
`reload()`, то есть не той формой, какая жила в коде, — правильно: в успешном пути
`connect()`).

## Ограничения (честно)

- Rust-гейты (`cargo fmt/clippy/test`) на этой карте не гонялись — правка чисто вебовая,
  `Cargo.*` и `src/**` не тронуты; их покрывают джобы CI `fmt`/`clippy`/`test`.
- CI на ветке гонялся: HEAD `bd4fbd96` — CI success, Security success.
- Не трогаю: `web/src/api.js`, синхронизацию и отключение подключения (это карта T4c-3).
