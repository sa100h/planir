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

Применял к рабочей копии `web/src/screens/calendar/index.js`, прогонял
`web/test/calendar.test.js` до/после:

- **(secret → password в теле запроса):** 7 → 6 проваловался тест на ровно-тело запроса.
- **`await reload()` вместо `await load()` в `reload()`:** 7 → 6, проваловался тест
  «ошибка reload сверху списка» (`reload is not defined` ловится).

Обе мутации отклоняются испытанием — дефекты защищены.

## Ограничения (честно)

- Rust-гейты (`cargo fmt/clippy/test`) на этой карте не гонял — правка чисто вебовая,
  `Cargo.*` не тронуты; их гоняет CI-джоба `test`/`cargo-fmt`.
- `watchman`/CI не подтверждал конкретную ветку локально; проганы приёмки/регрессии/мута
  проведены напрямую на рабочей копии без запуска CI.
- Не трогаю: `src/api.js`, синхронизацию/отключение подключения (это карта T4c-3).
