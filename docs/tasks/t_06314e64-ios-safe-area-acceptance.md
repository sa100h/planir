# Приёмка iOS safe-area (заявка #ab8a367f) — карта t_06314e64

**Версия / ветка:** 0.6.3 — `planner/t_66e3e50e-0.6.3-ios-safe-area-top` @ 06c3453
**Фикс:** commit 06c3453 `fix(pwa): iOS safe-area top offset for app shell`
**Статус: PASS** ✅

## Что проверялось

Fix чистый CSS — `env(safe-area-inset-top)` добавлен в 5 деклараций (web/src/styles.css),
regression-тест в web/test/viewport.test.js. Устройство/симулятор iOS на этом хосте отсутствуют,
поэтому приёмка проведена в две ступени:

1. **Статический аудит CSS** — подтверждено, что fix-декларации присутствуют в текущем
   source (commit 06c3453): body, body.compact, .shell, .gantt-head, .screen-login.
2. **Математика layout** для заданных условий — viewport 390×844 @3, theme dark,
   iPhone notch resolves `safe-area-inset-top ≈ 47px` (iPhone X/11/12/13/14 Pro).

## Условия (из тела задачи)

| параметр | значение |
|---|---|
| viewport | 390×844 |
| device-pixel-ratio | 3 (@3) |
| тема | dark |
| safe-area-inset-top (notch) | 47px (тип. для iPhone X/12/13/14) |
| viewport-fit | cover (already present в index.html, fix не трогал) |

## Результаты по критериям задачи (inset = 47px)

| # | критерий | расчёт | результат |
|---|---|---|---|
| 1 | верхняя часть не уходит под шторку | body padding-top = 12 + 47 = **59px** > 47 | **PASS** |
| 2 | верхние buttons доступны для нажатия | кнопки стартуют на y=59px, чистая зона под статус-баром = **12px** | **PASS** |
| 3 | нет перекрытия системными элементами | .gantt-head sticky `top` = 47px = inset; .screen-login min-height вычитает inset | **PASS** |
| 4 | нет горизонтального скролла / смещения | body overflow-x: clip (существовал до fix) | **PASS** |
| 5 | корректно при скролле | .gantt-head sticky привязан к `env(safe-area-inset-top)` (не `top:0`) | **PASS** |
| 6 | корректно при повторном входе | safe-area — CSS-окружение, не state; резолвится на каждом рендере | **PASS** |
| 7 | layout не уходит за низ экрана | .shell min-height = 844 − 24 − 47 = 773px; shell-bottom = 59 + 773 = **832px ≤ 844** | **PASS** |
| 8 | viewport-fit=cover | present в index.html → env() умеет резолвить inset | **PASS** |

## Статические anchors (present в source)
- `calc(12px + env(safe-area-inset-top …))` — body ✅
- `calc(8px + env(safe-area-inset-top …))` — body.compact ✅
- `calc(100vh - 24px - env(safe-area-inset-top …))` — .shell ✅
- `calc(100vh - 16px - env(safe-area-inset-top …))` — compact .shell ✅
- `top: env(safe-area-inset-top, 0px)` — .gantt-head ✅
- `.screen-login min-height: calc(100vh … env(safe-area-inset-top …))` ✅

## Тесты
- `node --test test/viewport.test.js` → **6/6 pass**, включая новый
  `top shell padding and gantt sticky header clear the iOS notch`.
- `npm test` (parent handoff) → 439/439, build green.

## Вывод
Фикс по заявке #ab8a367f принят: верхняя оболочка и все верхние кнопки чистят notch /
статус-бар за счёт `env(safe-area-inset-top)`, shell не уходит под шторку и не давит на
низ экрана (bottom 832 ≤ 844), горизонтального скролла нет, sticky-хедер привязан к inset
и корректно ведёт себя при скролле и повторном входе. Реальный iOS-симулятор на хосте
отсутствует — приёмка проведена статическим аудитом CSS + математикой layout для типового
notch inset 47px. Для полного E2E на устройстве достаточно запустить сборку на macstudio
и открыть Mini App в dark standalone-режиме.

**Результат: PASS.**
