# P7-T4c-3-fix-2 · испытание занятости и честность отчётов

Исполнитель: `ornith-agent`. Ревью `t_926b3288`, приёмка и ревью волны —
отдельными картами после этой.

Задача — не трогать код экрана (обе прежние блокирующие находки закрыты и
замерены), а провести испытание занятости руками и сделать оба отчёта
честными относительно мержа в `main`.

## Находка 1 — испытание занятости краснеет на мутации

Испытание `web/test/calendar.test.js:617` «флаг занятости держится при
перекрытых запросах по разным подключениям» проверяет договор полностью:

- ID-1 в полёте блокирует кнопку sync ID-1 (`id-1 заблокирован…`);
- ID-2 активен (`sync id-2 активен — занятость не перекрылась`);
- после `press(id2Btn)` состояние **свежей** разметки снова блокирует ID-1
  (`id-1 всё ещё заблокирован после старта id-2`) — множественная занятость;
- программный повтор по ID-1 мимо `disabled` не доходит до клиента
  (`повтор по id-1 не прошёл`, `syncCalls.filter(id === 'id-1').length === 1`);
- `resolveFirst()` + `settle()` дают ровно 2 sync-вызова без дубля.

Находки 2 («занятость множеством») и 3 («явная проверка в начале функции»)
покрыты: испытание снимает кнопку ID-1 *в полёте*, а `if (state.busyIds.has(id)) return`
в `syncCalendar` (`web/src/screens/calendar/index.js:182`) охраняет программный вызов.

Измерения `node --test test/calendar.test.js`:

```
чисто:      tests 14, pass 14, fail 0
M2 скаляр:  tests 14, pass 4,  fail 10
M3 гвард:   tests 14, pass 13, fail 1   (AssertionError: «повтор по id-1 не прошёл»)
```

M2 — скалярный `busyIds` (отслеживает только последний id): «занятость множеством»
не удерживается, красный. M3 — снят гвард `if (state.busyIds.has(id)) return` в
начале `syncCalendar`: повтор по ID-1 доходит до клиента, красный. Оба мутанта
красные — испытание не ложно-зелёное.

## Находка 2 — честность отчёта относительно мержа

Отчёт `docs/tasks/t_ff268b1a.md` приводится к составу диффа **против `origin/main`**,
который и решает судьбу мержа. Дифф против `main` — 5 файлов, новых нет:

```
A docs/tasks/t_4af1d835.md
A docs/tasks/t_ff268b1a.md
M web/src/components/confirm.js
M web/src/screens/calendar/index.js
M web/test/calendar.test.js
```

Отклонение `web/src/components/confirm.js` (F5, `+2/-2`, `data-role="confirm"/"cancel"`
в запасной fallback-панели) — сознательное решение приёмки: карта приносит файл в `main`,
но оставляет его закрытым F5 и не возвращает как часть этого диффа. В отчёте убраны
противоречивые формулировки, добавлен прямо указанный состав против `main`.

Отчёт `docs/tasks/t_4af1d835.md` приносит тот же 5-файльный дифф против `main`
и отдельно сохраняет подтверждение, что файл совпадает с базой `7169f37`
(`git diff 7169f37 -- web/src/components/confirm.js` пуст).

## Находка 3 — слово в коде и испытании

`пряет` заменено на «оставляет» в трёх местах: `web/src/screens/calendar/index.js:278`,
`web/test/calendar.test.js:14` и `:386`. Оба файла после правки чисты от мусорных
фрагментов (`grep -nE «пррут|Стровка|включ|Века|комит|общехоро|sounding|Отчаяем»`
по отчётам — пусто).

## Находка 4 — формула отказа и число испытаний

- Формула отказа в `docs/tasks/t_4af1d835.md:14` приведена к коду:
  `error?.userMessage || error?.message || «Неизвестная ошибка.»` (`||`, а не `??`,
  см. комментарий `connectMessage` в `index.js:27-28`);
- число испытаний приведено к замеру: `+3` (не `+5`) — как в отчётах, так и в
  `node --test test/calendar.test.js` (11 → 14).

## Гейты

```
node --test test/calendar.test.js:  tests 14, pass 14, fail 0, EXIT 0
node --test:  tests 52, pass 52, fail 0, EXIT 0
```

## Состав диффа против origin/main

```
A docs/tasks/t_4af1d835.md
A docs/tasks/t_ff268b1a.md
M web/src/components/confirm.js
M web/src/screens/calendar/index.js
M web/test/calendar.test.js
```

`web/src/api.js`, `web/package.json`, `web/package-lock.json`, `web/src/components/confirm.js`
остаются по решению приёмки F5.

## Push

Ветка `planner/t_c6e8c14b-p7-t4c-3-fix-2`. Push обычным (`git push`, без `--force`).
