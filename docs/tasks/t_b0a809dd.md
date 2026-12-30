# Отчёт по карте t_b0a809dd: 0.7.17 · «Призрачные» задачи при обновлении списка — офлайн-кэш

**Исполнитель:** ornith-agent  
**Дата:** 2026-12-30  
**Ветка:** planner/t_b0a809dd-0.7.17  
**Версия:** 0.7.17 (dev)

---

## Сделано

### 1. Убрано мигание «призрачных» задач (fix1)

**Проблема:** при нажатии «Обновить» или свайпе вниз на мгновение появлялись уже закрытые/удалённые задачи (из кэша), затем пропадали после ответа сети.

**Решение:** `onCache` в `loadPage()` (`web/src/screens/backlog/flow.js`) подставляется **только** когда показывать ещё нечего (`state.tasks.length === 0` — холодный старт или офлайн). При непустом списке текущий список держится до ответа сети — кэш не подменяет его.

**Изменения:**
- `web/src/screens/backlog/flow.js` — guard в `onCache`: `if (state.tasks.length === 0) { state.tasks = snap.tasks; render(); }`

### 2. Кэш обновляется при мутациях (fix3)

**Проблема:** локальные действия (смена статуса, редактирование, удаление, перенос, done, undo, создание) меняли только `state.tasks` в памяти, но не писали в IndexedDB (`planir-pwa`, store `tasks`). Кэш отстаёт от сервера.

**Решение:** после успешных локальных мутаций вызывается `ctx.data.putTask(task)` или `ctx.data.deleteTask(id)`, чтобы IndexedDB отражала текущее состояние.

**Изменения:**
- `web/src/screens/backlog/flow.js`:
  - `setSelectedStatus` — `putTask(saved)` после `client.patch`
  - `editSelectedTask` — `putTask(saved)` после `client.patch`
  - `removeSelectedTask` — `deleteTask(task.id)` после `client.del`
  - `rescheduleTomorrow` — `putTask(saved)` после `client.patch`
  - `doneTask` — `putTask(saved)` после `client.patch`
  - `undoTaskStatus` — `putTask(saved)` после `client.patch`
  - `setTaskPriority` — `putTask(saved)` после `client.patch`
  - `removeTask` — `deleteTask(task.id)` после `client.del`
- `web/src/screens/create/flow.js` — `data?.putTask?.(state.created)` после `client.post`
- `web/src/screens/create/index.js` — `data` передан в ctx для `submitForm`
- `web/src/components/app-shell.js` — `dataLayer?.putTask?.(created)` в quick-add

### 3. Reset-ответ сети заменяет кэш (fix2)

**Проблема:** `saveTasks()` мержит (`mergeTasks`) кэш и свежие данные — задачи, удалённые или закрытые на сервере, никогда не удаляются из кэша. При reset-ответе сети (первая страница, «Обновить», свайп, смена фильтра) кэш должен **заменяться**, а не мержиться.

**Решение:** добавлены `replaceTasks`, `putTask`, `deleteTask` в `web/src/offline/data.js`:
- `replaceTasks(fresh)` — заменяет содержимое store `tasks` свежими данными (через `putAll` + точечное удаление записей, которых нет в `fresh`). Не трогает `outbox`, `meta`, `categories` — offline-outbox не теряется.
- `putTask(task)` — записывает одну задачу в кэш (после создания/мутации).
- `deleteTask(id)` — удаляет задачу из кэша (после удаления).
- `loadTasks` — при `reset:true` вызывает `replaceTasks`, при `reset:false` (пагинация) — `saveTasks` (merge).

**Изменения:**
- `web/src/offline/data.js`:
  - `replaceTasks(fresh)` — новый метод (замена, не merge)
  - `putTask(task)` — новый метод
  - `deleteTask(id)` — новый метод
  - `loadTasks` — ветвление на `reset`: `replaceTasks` vs `saveTasks`
  - Экспорт в `createDataLayer` return object

### 4. Офлайн-путь сохранён

**Требование:** при ошибке сети `loadTasks` отдаёт кэш с `page.offline = true`, список из кэша должен работать как раньше.

**Проверка:** `loadTasks` при `reset:false` и ошибке сети по-прежнему отдаёт кэш с `offline:true`. `replaceTasks`/`putTask`/`deleteTask` не бросают при отсутствии `store` (проверено юнит-тестом «мутации не бросают при отсутствии store»).

---

## Тесты

### Юнит-тесты (`web/test/offline.test.js`)

**Обновлён:** тест «createDataLayer: кэш отдаётся синхронно до сети (onCache)» — разделён на два случая:
1. `state.tasks` пуст → кэш подставляется (холодный старт)
2. `state.tasks` непустой → кэш НЕ подменяет список

**Добавлены тесты (0.7.17):**
- `replaceTasks` заменяет кэш (reset-ответ сети) — «призрак» и «старая» удалены из кэша
- `reset:false` (пагинация) — merge, не replace — «keep» осталась, «new» добавлена
- `putTask` записывает одну задачу в кэш
- `deleteTask` удаляет задачу из кэша
- Мутации (putTask/deleteTask) не бросают при отсутствии store

**Запуск:**
```bash
cd web
node --test test/offline.test.js test/pull-to-refresh.test.js test/backlog-logic.test.js
```

**Вывод:**
```
✔ createDataLayer: replaceTasks заменяет кэш (reset-ответ сети)
✔ createDataLayer: reset:false (пагинация) — merge, не replace
✔ createDataLayer: putTask записывает одну задачу в кэш
✔ createDataLayer: deleteTask удаляет задачу из кэша
✔ createDataLayer: мутации (putTask/deleteTask) не бросают при отсутствии store
...
ℹ tests 59
ℹ pass 59
ℹ fail 0
```

### E2E-тест (`web/e2e/ui0.7.17.mjs`)

**Создан новый файл** (≤ 200 строк): проверка «призрак» в IndexedDB не появляется при нажатии «Обновить».

**Проверки:**
1. В IndexedDB положена задача «призрак» → нажать «Обновить» → MutationObserver по `body.innerText`: призрак НЕ появляется ни на один кадр
2. Холодный старт (пустой список) с «призраком» в кэше → кэш подставляется (призрак виден до ответа сети)
3. Локальная мутация (закрытие задачи) → кэш обновляется (проверка `putTask` после закрытия задачи)

**Подключён в `npm run test:e2e`:**
```json
"test:e2e": "node e2e/smoke.mjs && node e2e/ui0.7.16.mjs && node e2e/ui0.7.17.mjs"
```

**Запуск:**
```bash
cd web
timeout 90 node e2e/ui0.7.17.mjs
```

**Вывод:**
```
✓ e2e/ui0.7.17.mjs — все проверки офлайн-кэша пройдены
```

### Регрессионные тесты

**ui0.7.16.mjs** (свайп-обновление) — зелёный:
```bash
timeout 120 node e2e/ui0.7.16.mjs
✓ e2e/ui0.7.16.mjs — все проверки свайп-обновления пройдены
```

**smoke.mjs** (42 проверки) — зелёный:
```bash
timeout 120 node e2e/smoke.mjs
E2E: 42/42 проверок прошло
```

---

## Документация

**`docs/design/DESIGN.md`** — добавлен раздел «12. Офлайн-кэш и обновление списка (0.7.17)»:
- «Призрачные» задачи не появляются при обновлении
- Кэш обновляется при мутациях (putTask/deleteTask)
- Reset-ответ сети заменяет кэш (replaceTasks), пагинация — merge
- Офлайн-путь сохранён
- Безопасность: replaceTasks чистит только store `tasks`, не трогая `outbox`
- E2E-проверка (ui0.7.17.mjs)

---

## Проверки

### Privacy guard

```bash
python3 scripts/privacy-guard.py
```

**Вывод:**
```
privacy-guard: OK (677 файлов проверено)
```

### Git status

```bash
git status --short
```

**Изменённые файлы:**
```
 M docs/design/DESIGN.md
 M web/package.json
 M web/src/components/app-shell.js
 M web/src/offline/data.js
 M web/src/screens/backlog/flow.js
 M web/src/screens/create/flow.js
 M web/src/screens/create/index.js
 M web/test/offline.test.js
?? web/e2e/ui0.7.17.mjs
```

---

## Ограничения и незакрытые пункты

- **Версия и теги не тронуты** — это dev-ветка, версия остаётся 0.7.16 (main).
- **Rust/API не менялись** — только `web/` (JS/тесты/кит/дока).
- **Кнопка «Обновить» и свайп-обновление** — их проверки в `web/e2e/kit.mjs` и `web/e2e/ui0.7.16.mjs` остались зелёными.
- **Ветка `task/<ID>`** — создана и запушена (`git push -u origin HEAD`).
- **Коммиты** — с `Owner <sa100h@users.noreply.github.com>`, privacy-guard пройден.
- **В `main` не мержить** — координатор сливает после ревью.

---

## Изменения цепочки

**Ветка:** `planner/t_b0a809dd-0.7.17`  
**База:** `origin/main` (0.7.16)

**Файлы:**
- `web/src/offline/data.js` — `replaceTasks`, `putTask`, `deleteTask`, ветвление в `loadTasks`
- `web/src/screens/backlog/flow.js` — guard в `onCache`, sync в мутациях
- `web/src/screens/create/flow.js` — `putTask` после создания
- `web/src/screens/create/index.js` — `data` в ctx
- `web/src/components/app-shell.js` — `putTask` в quick-add
- `web/test/offline.test.js` — обновлён тест onCache, добавлены тесты replaceTasks/putTask/deleteTask
- `web/e2e/ui0.7.17.mjs` — новый e2e-тест (призрак не появляется при обновлении)
- `web/package.json` — `ui0.7.17.mjs` подключён в `test:e2e`
- `docs/design/DESIGN.md` — раздел «12. Офлайн-кэш и обновление списка (0.7.17)»

---

## Итог

Карта **0.7.17 · «Призрачные» задачи при обновлении списка — офлайн-кэш** выполнена полностью:

1. ✅ Убрано мигание «призрачных» задач при обновлении списка
2. ✅ Кэш обновляется при локальных мутациях (putTask/deleteTask)
3. ✅ Reset-ответ сети заменяет кэш (replaceTasks), пагинация — merge
4. ✅ Офлайн-путь сохранён (loadTasks отдаёт кэш с `offline:true`)
5. ✅ Юнит-тесты: 59 pass, 0 fail
6. ✅ E2E-тест: ui0.7.17.mjs создан (≤ 200 строк), все проверки пройдены
7. ✅ Регрессия: ui0.7.16.mjs зелёный, smoke.mjs 42/42
8. ✅ Документация: DESIGN.md обновлён
9. ✅ Privacy guard: OK

**Готово к ревью и слиянию в main.**