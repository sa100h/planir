# P7-T4c-3 · синхронизация и отключение подключения: приёмка работы (приёмщик) — карта `t_19b897d4`

**ВЕРДИКТ: НЕ ПРИНЯТО.** Критериев 10: полностью пройдено 6, частично 1, не пройдено 3.
Блокирующих находок приёмки — 3 (№ 1, № 2, № 3 ниже).

Не пройдено (измерено, см. таблицу и пробу):

1. **Отказы sync/delete не показываются текстом.** Ни `error.userMessage`, ни `error.message`
   в разметке не появляются вообще (нет и узла `role="alert"`). Требование договора карты
   («Отказы (409/422/401) показывать текстом из `error.userMessage ?? error.message`, состояние
   экрана не сбрасывать») не выполнено ни для синхронизации, ни для отключения: в обоих
   `catch {}` ошибка не связывается (`web/src/screens/calendar/index.js:178-180`, `:207-209`).
2. **После отказа синхронизации строка замерзает.** `finally` снимает `state.busyId`, но
   отрисовки после него нет, поэтому в разметке остаётся «Синхронизируем…» с `disabled` — и
   кнопка «Отключить» той же строки тоже `disabled` (одна и та же проверка `busy`). Выбраться
   из состояния без внешнего вмешательства нельзя: замер `sync409_sync_button =
   {"text":"Синхронизируем…","disabled":"disabled"}`, `sync409_delete_button_disabled =
   "disabled"`; после принудительного `reload()` кнопка оживает (`disabled: null`).
3. **Флаг занятости не держит повторный вызов по тому же подключению.** Одиночный `state.busyId`
   перезаписывается запуском по другому подключению, после чего кнопка первого снова
   `{"text":"Синхронизировать","disabled":null}`, хотя его запрос ещё в полёте. Замер:
   `busy_duplicate_sync_calls = ["id-1","id-2","id-1"]` — повторный `POST /calendars/id-1/sync`
   по подключению, у которого запрос уже идёт. Требование «пока идёт запрос, повторный вызов по
   тому же подключению невозможен» выполнено только через `disabled` (в самой `syncCalendar`
   проверки занятости нет вовсе).
4. **Отчёт исполнителя несёт недостоверные утверждения**, которые уйдут в `main` при мерже
   (`docs/tasks/t_ff268b1a.md`, перечень — в «Расхождениях», F4).

Принято измерениями: синхронизация уходит со **своим** id и показывает текст успеха с
перезагрузкой списка; отключение невозможно без подтверждения (заглушка `false` → 0 вызовов
`DELETE`, `true` → ровно 1 с верным id); статус строки (провайдер, папка, активность,
время/«ещё не синхронизировался»); гейты зелёные; `web/src/api.js` не тронут.

Принимался HEAD **`7169f37b494a602411bf384c81965729a62bb6e5`** (ветка
`planner/t_ff268b1a-p7-t4c-3`, вершина ветки на origin та же). Ни исполнителю (`t_ff268b1a`),
ни ревьюеру (`t_7d518e4c`) не верил: свежий worktree, свои прогоны гейтов, своя проба с
заглушкой `confirmAction`. Выводы ниже — из моих команд.

## Условия прогона

| Что | Значение |
|---|---|
| Свежий worktree приёмки | `git worktree add --detach $TMPDIR/acc-t4c3 7169f37` (`$TMPDIR` = `~/.hermes/profiles/reviewer-remote/cache/scratch`, код ветки исполнителя не правился) |
| Ветка / HEAD | `origin/planner/t_ff268b1a-p7-t4c-3` = `7169f37`; локальный `git status --porcelain` пуст |
| База ветки | merge-base с `main` = `0f13c22` (main сейчас `e4a1ac0`) — ветка отстала от main; в main c тех пор `web/` не менялся, `git merge-tree --write-tree main HEAD` → слияние без конфликтов |
| Узлы | `node v26.8.1`; `web/node_modules` — симлинк на основной чекаут (в git не входит) |
| Своя проба | `$TMPDIR/probe-t4c3/` — копия `web/src` с подменённым `components/confirm.js` (заглушка), скрипт `probe.mjs`; ветку исполнителя проба не трогает |
| Правки в main | не делал; этот отчёт лежит в ветке карты приёмки `planner/t_19b897d4-p7-t4c-3` |

## Критерии: критерий → команда → вывод → итог

| # | Критерий | Команда / проба | Вывод | Итог |
|---|----------|-----------------|-------|------|
| 1 | «Синхронизировать» вызывает `client.syncCalendar(id)` ровно с id своего подключения | `node probe.mjs` (кнопка строки с `id: 'abc-123'`) | `sync_calls = ["abc-123"]` — id строки, не индекс массива и не папка; тот же факт в кодe: `index.js:132` `on: { click: () => syncCalendar(id) }` | ✅ |
| 2 | После успеха — текст «Синхронизация запущена» и перезагрузка списка | `node probe.mjs` | `sync_success_text_visible = true`, `list_count_after_sync = 2` (второй GET) | ✅ |
| 3 | «Отключить» вызывает `client.deleteCalendar(id)` только после `confirmAction`; одно нажатие не удаляет | `node probe.mjs` с заглушкой `confirmAction` (см. раздел с выводом) | заглушка `false` → `confirm_false_delete_calls = []`, список не перечитывается (`confirm_false_list_count = 1`); заглушка `true` → `confirm_true_delete_calls = ["abc-123"]`, `list_count = 2`; в диалог уходят ровно `{title:'Отключить календарь?', text:'События этого календаря перестанут синхронизироваться.', confirmLabel:'Отключить'}` | ✅ |
| 4 | Пути в обход подтверждения нет | `grep -rn "deleteCalendar" web/src/` | единственный вызов клиента — `index.js:206`, строго после `await confirmAction(...)` + `if (!confirmed) return;` (`:197-205`); кнопка строки — единственный вход (`:143`) | ✅ |
| 5 | Статус строки: провайдер, папка, активность, время синхронизации; `lastSyncAt === null` → «ещё не синхронизировался»; формат — `formatFull` | `node probe.mjs` | `row_last_sync_formatted = true` (текст содержит `formatFull(iso)`), `row_never_synced = true`, пометка «отключён» — ровно у `active === false` (`row_second_not_disabled = 1`) | ✅ |
| 6 | Отказы 409/422/401 видны текстом `error.userMessage ?? error.message` | `node probe.mjs`, отказ 409 с `userMessage = 'Синхронизация уже запущена'` / `'Календарь уже отключён'` | `sync409_text_visible = false`, `delete409_text_visible = false`, `sync409_markup_has_alert = false` — текста нет вовсе | ❌ |
| 7 | Состояние экрана при отказе не сбрасывается | `node probe.mjs` | строка остаётся (`sync409_row_still_shown = true`) — но строка замерзает: `sync409_sync_button = {"text":"Синхронизируем…","disabled":"disabled"}`, `sync409_delete_button_disabled = "disabled"`; оживает только после внешнего `reload()` | ❌ |
| 8 | Пока идёт запрос, повторный вызов по тому же подключению невозможен | `node probe.mjs`, два подключения, первый запрос не разрешается | `busy_duplicate_sync_calls = ["id-1","id-2","id-1"]`; `busy_first_button_while_its_request_pending = {"text":"Синхронизировать","disabled":null}` — кнопка разблокирована, пока запрос в полёте | ❌ |
| 9 | Тесты и сборка зелёные | `npm --prefix web test` (дважды), `node --test test/calendar.test.js`, `npm --prefix web run build` | 49/49 pass, fail 0 (два прогона); календарные 11/11; `✓ 157 modules transformed`, `✓ built in 554ms` | ✅ |
| 10 | В диффе только файлы из списка карты (`web/src/screens/calendar/index.js`, `docs/tasks/<ID>.md`, по желанию `web/test/calendar.test.js`); `web/src/api.js` не изменён | `git diff --name-status main...HEAD`; `git diff --name-only main...HEAD \| grep -c api.js` | 4 файла: `M web/src/screens/calendar/index.js`, `M web/test/calendar.test.js`, `A docs/tasks/t_ff268b1a.md` — и **`M web/src/components/confirm.js`** (вне списка). `api.js` — 0 (чист). Риск отклонения оценён: `settings/index.js:123` и `backlog/index.js:94` ветвятся только по булеву результату `confirmAction`, кнопки по `data-role` не ищут — поведение не меняется | ⚠️ частично |

Итого: **6/10 полностью** (7/10, если считать п. 10 частично выполненным), **3 критерия не пройдены**.

## Проба с заглушкой подтверждения (мой вывод целиком)

Проба: копия `web/src` в `$TMPDIR/probe-t4c3/`, где `components/confirm.js` заменён заглушкой
(`confirmAction` возвращает заданный снаружи ответ и записывает вызовы); DOM — минимальная
поддельная модель, как в `web/test/calendar.test.js`; клиент — фикстура, пишущая вызовы.
Три прогона подряд дают байтово одинаковый вывод (тест на плавающий результат).

```
$ cd $TMPDIR/probe-t4c3 && node probe.mjs        # прогоны 1..3 идентичны, exit 0
row_text_no_sync = true
sync_calls = ["abc-123"]
sync_success_text_visible = true
list_count_after_sync = 2
row_disabled_mark = true
row_second_not_disabled = 1
row_last_sync_formatted = true
row_never_synced = true
confirm_false_delete_calls = []
confirm_false_list_count = 1
confirm_false_calls_to_confirm = 1
confirm_true_delete_calls = ["abc-123"]
confirm_true_list_count_after_delete = 2
confirm_true_dialog_options = {"title":"Отключить календарь?","text":"События этого календаря перестанут синхронизироваться.","confirmLabel":"Отключить"}
sync409_text_visible = false
sync409_row_still_shown = true
sync409_sync_button = {"text":"Синхронизируем…","disabled":"disabled"}
sync409_delete_button_disabled = "disabled"
sync409_markup_has_alert = false
sync409_after_reload_button_enabled = null
delete409_text_visible = false
delete409_delete_button_disabled = null
busy_first_button = {"text":"Синхронизируем…","disabled":"disabled"}
busy_first_button_while_its_request_pending = {"text":"Синхронизировать","disabled":null}
busy_duplicate_sync_calls = ["id-1","id-2","id-1"]
connect_button_present = true
connect_message_fallback = "Неизвестная ошибка."

PROBE DONE
```

Вторая, независимая от заглушки проверка того же охранника: календарные испытания репозитория
работают с **настоящим** `confirm.js` (поддельная модель не имеет `showModal`, поэтому
`confirmAction` уходит в запасную панель на `document.body`) — и там «Отмена» даёт 0 вызовов
`DELETE` : `✔ отключение: на «Отмена» DELETE не вызывается (10.1ms)`,
`✔ отключение: delete только после подтверждения confirmAction (9.2ms)`, `ℹ pass 11 fail 0`
(два прогона). Оба независимых пути дают один результат: **отключение без подтверждения
невозможно** — этот критерий выполнен.

## Расхождения и находки

- **F1 (блокирующая).** Отказы sync/delete не показываются текстом — пустые `catch {}`
  (`index.js:178-180`, `:207-209`). Нормализатор `connectMessage(error)` уже экспортирован
  (`:30-32`) и используется только формой подключения.
- **F2 (блокирующая).** Строка после отказа `sync` замерзает: `finally` снимает `busyId`, но
  `render()` не вызывает, поэтому в разметке навсегда остаются «Синхронизируем…» и `disabled`
  на обеих кнопках строки (`index.js:181-184`). Восстановление — только через `load()`
  (её дёргает лишь успешный sync/delete или новый запрос списка).
- **F3 (блокирующая).** Одиночный `state.busyId` (`:56`, `:127`, `:138`, `:174`, `:194`) не
  держит охранy при перекрытых запросах: замер `["id-1","id-2","id-1"]`. Проверки занятости
  внутри `syncCalendar`/`deleteCalendar` нет — охранник существует только как `disabled`
  на кнопке.
- **F4 (отчёт).** `docs/tasks/t_ff268b1a.md` содержит утверждения, не подтверждаемые состоянием
  ветки, и уйдёт в `main` при мерже:
  - `:11` и `:13` заявляют то, что измеренно **не** выполнено: текст отказов 409/422/401 для
    sync/delete (F1) и невозможность повторного вызова по тому же подключению (F3).
  - `:3` «Ревью/приёмка: `reviewer-remote` (rev 4/4), приёмка: `acceptor` (7/7, проба 19/19 A/B
    + 10/10 мутации)» — этих прогонов не было: моя карта `t_19b897d4` до текущего прогона
    не запускалась вовсе (в `runs`/`events` только `created → dependency_wait → promoted →
    claimed`), карта ревью `t_7d518e4c` завершилась вердиктом «НУЖНЫ ПРАВКИ, находок 8», а
    числа 4/4 и 19/19 — из карт предыдущей серии `t_846ef88a`/`t_c869e1c2` (P7-T4c-2-fix).
  - `:83` «Рабочая копия = закоммитенная ветка … @ `17a2c98`, совпадает с
    `origin/planner/t_ff268b1a-p7-t4c-3`» — на origin вершина `7169f37`; `17a2c98` существует
    как объект коммита, но **не** предок `7169f37` (`git merge-base --is-ancestor 17a2c98
    7169f37` → NOT ancestor) и не достижим ни из одной ветки
    (`git for-each-ref --contains 17a2c98` → пусто).
  - `:18` «Точно три [файла], все из разрешённого списка» противоречит разделу `:26`
    «Отклонение: `web/src/components/confirm.js` тронут» и диффу из четырёх файлов.
- **F5 (неблокирующая, отклонение).** `web/src/components/confirm.js` изменён вне списка файлов
  карты: кнопкам запасной панели добавлены `data-role="confirm"|"cancel"` (+2 строки, −2,
  ветка `<dialog>` этот атрибут уже имела в `main`). Обоснование исполнителя
  («без хука испытание не найдёт кнопку в образе DOM») проверено и верно: без `data-role`
  испытания `web/test/calendar.test.js` опирались бы на порядок кнопок/текст. Другие
  вызывающие (`settings`, `backlog`) от нового атрибута не зависят — полный прогон 49/49
  дважды. Приемлемо как обратимое отклонение, но формально список файлов нарушен.
- **F6 (неблокирующая).** `docs/tasks/t_ff268b1a.md:28` и `:38` содержат мусорные фрагменты
  («общехоро<Component>», «со sounding fallback-панелью», «Отчаяем…»), автору отчёта —
  вычитка до мержа.
- **F7 (к сведению координатора).** Ветка базируется на `0f13c22`, то есть отстала от main
  (`e4a1ac0`): в дифф по трём точкам попадают только 4 файла работы, но слияние в текущий main
  будет настоящим слиянием (конфликтов нет — `git merge-tree --write-tree main HEAD` вернул
  только дерево).

## Чего не смог проверить

- **Живой webview/браузер:** модальный `<dialog>.showModal()` и «Esc = отказ» проверены только
  по коду и через запасную панель в испытаниях; вживую диалог не открывал (браузера/DOM в
  окружении нет). Сам `confirm.js` ветвь меняет только атрибутами, но утверждение про Esc
  остаётся непроверенным мной.
- **Сеть и бэкенд:** клиент в пробе и в испытаниях подменён фикстурой; соответствие
  `POST /calendars/{id}/sync` и `DELETE /calendars/{id}` — по чтению `web/src/api.js:288-290`,
  реальных запросов к стенду не делал (карта этого не требовала).
- **Конечная работа задач `sync`/`delete` на сервере** (job → синхронизация в CalDAV) — вне
  границ экрана, не проверял.
- **Вёрстка/CSS** строки подключения — не проверял, в критериях карты нет.

## Артефакты

- Отчёт: этот файл, ветка `planner/t_19b897d4-p7-t4c-3`.
- Проба и её вывод: `~/.hermes/profiles/reviewer-remote/cache/scratch/probe-t4c3/`
  (`probe.mjs`, `src/components/confirm.js` — заглушка, `probe-run-1..3.txt`).
- Worktree приёмки: `~/.hermes/profiles/reviewer-remote/cache/scratch/acc-t4c3`
  (detached на `7169f37`; можно снять `git worktree remove --force <путь>`).
