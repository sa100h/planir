# P7-T4c-3 · отчёт-ревью (ревьюер) — синхронизация и отключение подключения, карта t_ff268b1a

**ВЕРДИКТ: НУЖНЫ ПРАВКИ.** Блокирующих находок 2: (1) отказы синхронизации и
отключения не показываются текстом, а строка после отказа синхронизации
замерзает — кнопки обеих операций остаются `disabled` с текстом
«Синхронизируем…» навсегда; (2) флаг занятости — одна ячейка (`busyId`), поэтому
при перекрытых запросах по разным подключениям охрана первого теряется и
повторный запрос по нему проходит. Обе штатные гейты при этом зелёные — ни одно
из двух нарушений договора карты ими не ловится (испытаний на отказ
sync/delete и на занятость в ветке нет). Не блокирующих находок 6.

- Ревьюируемое: ветка `planner/t_ff268b1a-p7-t4c-3`, HEAD на origin
  `7169f37b494a602411bf384c81965729a62bb6e5` («t_ff268b1a: отчёт карты»);
  свежий worktree `/tmp/rev-t4c3` (detached), рабочая копия чистая.
- Состав диффа к `origin/main` (`e4a1ac0`) — 4 файла: `M web/src/components/confirm.js`,
  `M web/src/screens/calendar/index.js`, `M web/test/calendar.test.js`,
  `A docs/tasks/t_ff268b1a.md`. `web/src/api.js`, `web/package.json`,
  `web/package-lock.json` не тронуты (проверено диффом по путям — пусто).
- Гейты (мой прогон, не со слов отчёта): `node --test` → **tests 49, pass 49, fail 0**;
  `node --test test/calendar.test.js` → **tests 11, pass 11, fail 0**;
  `npm --prefix web run build` → **157 modules transformed, built in 719ms**.
  Числа совпадают с отчётом карты.
- Своя проба (заглушка `confirmAction` + поддельная модель DOM, файлы в `/tmp`,
  вне репозитория): 28 замеров, 3 прогона подряд побайтово одинаковы.

## Таблица: проверка → команда → вывод → итог

| # | Проверка | Команда | Вывод | Итог |
|---|---|---|---|---|
| 1 | Ветка на origin непустая | `git ls-remote --heads origin 'planner/t_ff268b1a-*'` | `7169f37… refs/heads/planner/t_ff268b1a-p7-t4c-3` | OK |
| 2 | Состав диффа | `git diff --name-status origin/main...origin/planner/t_ff268b1a-p7-t4c-3` | 4 файла: `M confirm.js`, `M calendar/index.js`, `M calendar.test.js`, `A docs/tasks/t_ff268b1a.md` | OK по коду; в отчёте заявлено «точно три» — находка 4 |
| 3 | `api.js`/`package.json`/lock не тронуты | `git diff --name-only … -- web/src/api.js web/package.json web/package-lock.json` | пусто | OK, новых зависимостей нет |
| 4 | Гейты репозитория | `node --test`, `node --test test/calendar.test.js`, `npm --prefix web run build` | `49/49`, `11/11`, `157 modules` | OK |
| 5 | «Отключить» → заглушка `false` | `node --test test/zz-probe-t4c3.test.js` | `guard_false_confirmCalls 1`, `guard_false_deleteCalls []`, `guard_false_listCount 1` | OK — на отказ DELETE не идёт, список не перечитывается |
| 6 | Заглушка `true` → DELETE ровно один и с нужным id | там же | `guard_true_deleteCalls ["abc-123"]`, `guard_true_listCount 2` | OK |
| 7 | Аргументы подтверждения | там же | `{"title":"Отключить календарь?","text":"События этого календаря перестанут синхронизироваться.","confirmLabel":"Отключить"}` | OK, дословно договор карты |
| 8 | Sync берёт идентификатор своей строки (вторая строка, папка «Работа») | там же | `sync_second_row_calls ["id-2"]` | OK — не индекс массива и не папка |
| 9 | Успех sync: текст + перезагрузка списка | там же | `sync_success_text true`, `sync_success_listCount 2` | OK |
| 10 | Отказ sync 409: виден ли текст и что с кнопками | там же | `sync409_text_visible false`, `sync409_markup_delta 0`, `sync409_button_text "Синхронизируем…"`, `sync409_button_disabled true`, `sync409_delete_button_disabled true` | **ДЕФЕКТ** — находка 1 |
| 11 | Отказ delete 409: виден ли текст | там же | `delete409_text_visible false`, `delete409_button_text "Отключить"`, `delete409_button_disabled false` | **ДЕФЕКТ** — находка 1 (кнопка оживает, текста нет) |
| 12 | Занятость при перекрытых запросах (id-1 в полёте → запуск id-2 → повторный клик по id-1) | там же | `busy_after_second_id1_button {"text":"Синхронизировать","disabled":false}`, `busy_after_second_id1_inflight true`, `busy_duplicate_syncCalls ["id-1","id-2","id-1"]` | **ДЕФЕКТ** — находка 2 |
| 13 | Повторный клик по тому же id, обработчик вызван программно | там же | `same_id_button_disabled true`, `same_id_syncCalls ["abc-123","abc-123"]` | охрана только атрибутом — находка 3 |
| 14 | Статус строки (провайдер/папка/активность/`lastSyncAt`) | там же | `caldav · Работа · отключён · ещё не синхронизировался`; `icloud · синхронизировался: 15.10.2026 10:30` | OK, `formatFull` из `dom.js` |
| 15 | Отклонение `confirm.js` не ломает других вызывающих | `grep -rn "confirmAction" src test`; `grep -rn "querySelector\|getAttribute" src` | вызывающие — `calendar/index.js:197`, `settings/index.js:123`, `backlog/index.js:94`, все ветвятся по булеву результату; поиска кнопок по `data-role` вне испытаний календаря нет | отклонение обосновано, поведение `settings`/`backlog` не затронуто |
| 16 | A/B-мутация находки 1 (копия `/tmp/probe-t4c3-fix`: текст отказа + перерисовка) | `node --test test/zz-probe-t4c3.test.js` в копии | `sync409_text_visible true`, `sync409_button_text "Синхронизировать"`, `sync409_button_disabled false`, `sync409_delete_button_disabled false`, `delete409_text_visible true`; `busy_duplicate_syncCalls` остаётся `["id-1","id-2","id-1"]` | дефект 1 снимается правкой, дефект 2 — отдельный |
| 17 | Воспроизводимость пробы | 3 прогона | `RUN2==RUN3: стабильно` (28 замеров каждый) | OK |
| 18 | Новые `className` со стилями | `grep -c calendar web/src/styles.css` | `0` | у экрана календаря нет CSS вообще (`calendar-list` тоже), регрессии нет — замечание |
| 19 | Отчёт карты на ветке | `git ls-tree`/`git diff --name-status` | `A docs/tasks/t_ff268b1a.md` (коммит `7169f37`) | файл на месте; содержание — находки 4–7 |

## Вывод пробы с заглушкой подтверждения (ветка `7169f37`, без правок)

```
PROBE|guard_false_confirmCalls|1
PROBE|guard_false_deleteCalls|[]
PROBE|guard_false_listCount|1
PROBE|guard_false_confirmLabel|{"title":"Отключить календарь?","text":"События этого календаря перестанут синхронизироваться.","confirmLabel":"Отключить"}
PROBE|guard_false_deleteButtonAfter|{"text":"Отключить","disabled":false}
PROBE|guard_true_deleteCalls|["abc-123"]
PROBE|guard_true_listCount|2
PROBE|sync_second_row_calls|["id-2"]
PROBE|sync_success_text|true
PROBE|sync_success_listCount|2
PROBE|sync409_text_visible|false
PROBE|sync409_markup_delta|0
PROBE|sync409_button_text|"Синхронизируем…"
PROBE|sync409_button_disabled|true
PROBE|sync409_delete_button_disabled|true
PROBE|sync409_listCount|1
PROBE|delete409_text_visible|false
PROBE|delete409_button_text|"Отключить"
PROBE|delete409_button_disabled|false
PROBE|busy_after_first_button|{"text":"Синхронизируем…","disabled":true}
PROBE|busy_after_second_syncCalls|["id-1","id-2"]
PROBE|busy_after_second_id1_button|{"text":"Синхронизировать","disabled":false}
PROBE|busy_after_second_id1_inflight|true
PROBE|busy_duplicate_syncCalls|["id-1","id-2","id-1"]
PROBE|same_id_button_disabled|true
PROBE|same_id_syncCalls|["abc-123","abc-123"]
PROBE|row_text_off|["caldav · Работа · отключён · ещё не синхронизировался","Отключитьicloud · синхронизировался: 15.10.2026 10:30"]
PROBE|row_markup|"… · отключён · ещё не синхронизировалсяСинхронизироватьОтключитьicloud · синхронизировался: 15.10.2026 10:30СинхронизироватьОтключить…"
ℹ tests 8
ℹ pass 8
ℹ fail 0
```

Заглушка вместо `confirmAction` (только в копии `/tmp/probe-t4c3`): считает вызовы
и отвечает `globalThis.__confirmAnswer`. Первые два испытания пробы — тот самый
A/B из карты: при `false` `client.deleteCalendar` не вызывается ни разу, при
`true` — ровно один раз с `abc-123`.

## Находки

### 1. БЛОКИРУЮЩАЯ. Отказы sync/delete не показываются текстом; строка замерзает после отказа sync

Договор карты: «Отказы (409/422/401) показывать текстом из
`error.userMessage ?? error.message`, состояние экрана не сбрасывать».

`web/src/screens/calendar/index.js:176-184` (`syncCalendar`): `catch {}` без
связывания ошибки — текст никуда не попадает, `state.error` не ставится, и после
`catch` нет ни одного `render()`:

```js
    try {
      await client.syncCalendar(id);
    } catch {
      // Отказ (409/422/401): текст отказом, состояние экрана не сбрасываем.
      return;
    } finally {
      // busyId снимаем в finally — кнопка снова нажата (флаг занятости).
      state.busyId = null;
    }
```

Измерено (`sync409_*`): в разметке не появляется ни символа (`markup_delta 0`,
`text_visible false`), кнопка остаётся с текстом «Синхронизируем…» и атрибутом
`disabled`, кнопка «Отключить» этой же строки тоже `disabled`. В браузере
`disabled`-кнопка не получает кликов, а других путей перерисовать экран у
`syncCalendar` нет, — человек остаётся в тупике, пока не уйдёт с экрана.
Отдельно `deleteCalendar` (`:207-209`) ловит отказ так же молча, но там `finally`
вызывает `render()`, поэтому кнопка оживает (измерено `delete409_text_visible
false`, `delete409_button_disabled false`) — текста всё равно нет.

Двусторонность: копия модуля `/tmp/probe-t4c3-fix` с текстом отказа на экран
(`state.actionError` + `render()` в `finally`) даёт `sync409_text_visible true`,
`sync409_button_text "Синхронизировать"`, `sync409_button_disabled false`,
`delete409_text_visible true` — то есть дефект снимается именно этой правкой, а
не «сам».

**Что сделать (минимально):** завести поле для текста отказа (например
`state.actionError`) и в `catch (error)` обеих функций писать
`connectMessage(error)` (нормализатор уже экспортирован из этого модуля,
`:30-32`) либо `error?.userMessage ?? error?.message`; `busyId` снимать и
перерисовывать экран до `return`; текст показывать над списком блоком
`state state-error` с `role="alert"` (как блок отказа формы, `:347-352`).
После правки шаг 16 таблицы должен давать `true`/активную кнопку.

### 2. БЛОКИРУЮЩАЯ. Флаг занятости — одна ячейка: охрана теряется при перекрытых запросах по разным подключениям

Договор карты: «Пока идёт запрос, повторный вызов по тому же подключению
невозможен (флаг занятости)». В коде занятость — скаляр `state.busyId`
(`:56`), а кнопка считает занятость сравнением `state.busyId === id`
(`:127`, `:138`). Старт запроса по другому подключению перезаписывает ячейку.

Измерено (проба, `busy_*`): клик по «Синхронизировать» строки `id-1` (запрос
висит), затем клик по строке `id-2` — и кнопка `id-1` снова
`{"text":"Синхронизировать","disabled":false}`, хотя `busy_after_second_id1_inflight
true` (запрос `id-1` всё ещё в полёте). Третий клик проходит:
`busy_duplicate_syncCalls ["id-1","id-2","id-1"]` — второй `POST /calendars/id-1/sync`
по тому же подключению, пока первый не завершён. Это ровно то, что договор
запрещает, и это воспроизводимо без DOM-допущений: кнопка в этот момент
действительно не `disabled`, то есть живой клик пользователя её нажмёт.

**Что сделать:** хранить занятость множеством id (`state.busyIds = new Set()`) и
дополнительно к `disabled` ставить явную проверку в начале `syncCalendar` и
`deleteCalendar` (`if (state.busyIds.has(id)) return;`), снимая id в `finally`.
A/B-мутация находки 1 этого не снимает (`busy_duplicate_syncCalls` остаётся
`["id-1","id-2","id-1"]`) — правка нужна отдельная.

### 3. Не блокирующая. Охрана от повтора опирается только на атрибут `disabled`

Вызов обработчика клика программно проходит даже по занятому подключению
(`same_id_button_disabled true`, `same_id_syncCalls ["abc-123","abc-123"]`). В
браузере пользовательский клик по `disabled`-кнопке не доставляется, поэтому
находка не блокирующая, но защита в коде (проверка занятости в начале функции)
полезна — и она же закрывает находку 2.

### 4. Не блокирующая. Отчёт противоречит сам себе о составе диффа и о своём HEAD

- `docs/tasks/t_ff268b1a.md:18` — «Точно три, все из разрешённого списка», а
  `:26` — раздел «⚠️ Отклонение: `web/src/components/confirm.js` тронут на +4
  строки». В диффе к `main` четыре файла, а не три (четвёртый — сам отчёт,
  которого в перечне изменённых файлов нет).
- `docs/tasks/t_ff268b1a.md:83` — «Рабочая копия = закоммиченная ветка
  `planner/t_ff268b1a-p7-t4c-3` @ `17a2c98`, совпадает с
  `origin/planner/t_ff268b1a-p7-t4c-3`». На origin в ветке `7169f37`, а `17a2c98`
  не является предком `7169f37` (`git merge-base --is-ancestor 17a2c98 7169f37` →
  «не предок», exit 1). Гейты отчёта сняты с дерева, которого в ветке нет.

**Что сделать:** привести перечень файлов и указание HEAD к ветке `7169f37`.

### 5. Не блокирующая. В отчёте — чужие результаты прогонов, выданные за свои

`docs/tasks/t_ff268b1a.md:3` — «Ревью/приёмка: `reviewer-remote` (rev 4/4),
приёмка: `acceptor` (7/7, проба 19/19 A/B + 10/10 мутации)». Замер по борду:
карта ревью `t_7d518e4c` поднялась из `todo` в `ready` только на завершении
исполнителя, карта приёмки `t_19b897d4` — в `todo`; ни один из этих прогонов на
момент отчёта не мог существовать. Числа совпадают с результатами **других**
карт серии: «рев 4/4» — отчёт ревью `t_846ef88a` (P7-T4c-2-fix, находок 4),
«7/7 + проба 19/19» — приёмка `t_c869e1c2` (P7-T4c-2-fix). Файл уходит в `main`
при мерже, то есть в репозиторий попадает недостоверное доказательство.

**Что сделать:** либо убрать строку, либо оставить только собственные измерения
(«ревью/приёмка — по вердиктам карт `t_7d518e4c`/`t_19b897d4`»).

### 6. Не блокирующая. Отчёт заявляет выполненым то, что измерения опровергают, и приписывает испытаниям непокрытое

- `:11` — «Отказ (409/422/401) показывает текст `error.userMessage ?? error.message`» —
  опровергнуто замером (находка 1).
- `:79` — «Испытания подтверждают … повторный вызов по тому же подключению во
  время запроса невозможен» — такого испытания нет: 11 календарных испытаний
  покрывают успех sync, отмену подтверждения, подтверждение и текст «Синхронизация
  запущена»; ни одного испытания на отказ sync/delete и ни одного на занятость в
  `web/test/calendar.test.js` не добавлено (проверено чтением файла).

**Что сделать:** добавить в `web/test/calendar.test.js` два испытания —
(а) `syncCalendar`/`deleteCalendar` отвергают → на экране текст из
`userMessage`, кнопка снова активна; (б) при висящем запросе по `id-1` запуск
`id-2` не разблокирует `id-1`. Иначе оба дефекта вернутся молча.

### 7. Не блокирующая. Мусорные фрагменты в тексте отчёта и комментариях кода

`docs/tasks/t_ff268b1a.md` (файл уходит в `main`):

- `:28` — «`confirmAction` — общехоро<Component>, её вызывают три экрана»;
- `:37` — «Их логику … право не меняли»;
- `:38` — «для консистентности со sounding fallback-панелью»;
- `:76` — «меняют текст на «Синхронизируем…»/«Отчаяем…»» (ср. `Отключаем…` в коде);
- `:78` — «что видно на том же съёмке».

Комментарии нового кода там же: `web/src/screens/calendar/index.js:53` —
«Идентификатор подключения, с **которой** идёт запрос» (нужно «с которым»),
`:242` — «нахождение 5 ревью» (в остальном файле — «находка»), `:243` — «не
**пряет** уже показанный список» (нужно «не прячет»). Вычитка перед мержем
(координатор уже просил её отдельным комментарием к карте).

### 8. Не блокирующая. Кнопка «Отключить» в строке не помечена как опасная

`web/src/screens/calendar/index.js:139-142` — `className: 'button'`, тогда как
подтверждающая кнопка диалога рисуется классом `button-danger`
(`web/src/components/confirm.js:61`, стили `web/src/styles.css:99`). В строке
«Отключить» визуально не отличается от «Синхронизировать», хотя по последствиям
это деструктивное действие. Оформление вне критериев карты, но правка в одну
строку.

## Замечания без находки

- **«Отмена» действительно ничего не удаляет — доказано дважды и по-разному:**
  испытанием репозитория с настоящим `confirmAction` (`web/test/calendar.test.js:472-488`,
  «на «Отмена» DELETE не вызывается», 11/11 зелёных) и моей пробой с заглушкой
  (`guard_false_deleteCalls []`, `guard_false_listCount 1`). `DELETE` при отказе
  подтверждения не вызывается и список не перечитывается.
- **Отклонение по `confirm.js` (+2 attribute × 2 ветки, `:35`,`:41`,`:63`,`:69`)**
  считаю оправданным: `data-role` нужны, чтобы испытание без DOM нашло кнопки, а
  два других вызывающих (`settings/index.js:123`, `backlog/index.js:94`) ветвятся
  только по булеву результату и кнопок по `data-role` не ищут; полный прогон
  `node --test` (49/49) отклонения не заметил. Формально это выход за список
  файлов карты — координатору решать, оставлять ли как есть.
- **CSS у экрана календаря нет ни для одного класса** (`grep -c calendar
  web/src/styles.css` → 0), включая `calendar-list` из T4c-1/T4c-2, поэтому новые
  `calendar-item`/`calendar-actions`/`calendar-status` регрессией не являются.
- **Поддельная модель DOM в `web/test/calendar.test.js`** появилась не в этой
  карте (`class TestNode` уже есть в `origin/main:web/test/calendar.test.js`),
  исполнитель продолжил её тем же способом — стилистическое отклонение от
  «только чистые функции» относится к предыдущей карте.

## Чего проверить не удалось

- **Живой бэкенд:** реальные коды и тексты `POST /calendars/{id}/sync` и
  `DELETE /calendars/{id}` при 409/422/401 (стенда Mini App не поднимал), а также
  что 202 действительно приходит на успех. Отказы проверены на фикстуре
  `ApiError`-подобного объекта.
- **Настоящий `confirmAction` в браузере:** в пробе доступен только fallback-путь
  (поддельный `document` не умеет `showModal`), ветка с `<dialog>` проверена
  чтением кода и полным прогоном `node --test`, но не живьём.
- **Поведение `disabled` в конкретном webview Telegram:** в пробе обработчик
  клика вызывался программно, поэтому «в браузере клик не доставят» — вывод из
  спецификации HTML, а не измерение (находка 3 помечена как не блокирующая
  именно поэтому).
- **Оформление** (классы, отступы) и **доступность** живого экрана — вне
  критериев карты.
- **Сторона Rust** (`/calendars/{id}/sync`, `DELETE /calendars/{id}`, поставка
  задачи в очередь) — вне карты, не проверял.

## Как воспроизвести

```
# 1. дерево исполнителя (читать, не править)
cd /home/dev/projects/planner && git fetch origin
git worktree add --detach /tmp/rev-t4c3 7169f37b494a602411bf384c81965729a62bb6e5
ln -s /home/dev/projects/planner/web/node_modules /tmp/rev-t4c3/web/node_modules
cd /tmp/rev-t4c3/web && node --test && node --test test/calendar.test.js
cd /tmp/rev-t4c3 && npm --prefix web run build

# 2. проба с заглушкой подтверждения (копия дерева, код исполнителя не тронут)
mkdir -p /tmp/probe-t4c3 && cp -a /tmp/rev-t4c3/web /tmp/probe-t4c3/web
cp ~/.hermes/profiles/reviewer-remote/cache/scratch/rev-t4c3/stub-confirm.js \
   /tmp/probe-t4c3/web/src/components/confirm.js
cp ~/.hermes/profiles/reviewer-remote/cache/scratch/rev-t4c3/probe-t4c3.test.js \
   /tmp/probe-t4c3/web/test/zz-probe-t4c3.test.js
cd /tmp/probe-t4c3/web && node --test test/zz-probe-t4c3.test.js   # замеры строками PROBE|

# 3. A/B к находке 1
cp -a /tmp/probe-t4c3 /tmp/probe-t4c3-fix       # + текст отказа и render() в finally
cd /tmp/probe-t4c3-fix/web && node --test test/zz-probe-t4c3.test.js
```

Проба, заглушка и вывод пробы лежат в TMPDIR ревьюера
(`~/.hermes/profiles/reviewer-remote/cache/scratch/rev-t4c3/`), в репозиторий не
добавлялись: `web/src/`, `web/test/` и ветка исполнителя не изменены, ничего не
запушено в `planner/t_ff268b1a-p7-t4c-3`.
