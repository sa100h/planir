# Fix: vite 8.3.4 → 8.4.4 (GHSA-p4f5-76q4-ffq7)

**Дата:** 2026-12-20 · **Карта:** t_df3e574a · **Ветка:** planner/t_df3e574a-fix-vite-8.3.4-8.4.4-critical-ghsa-p4f5

## Суть
`web/package.json` → `devDependencies.vite = "8.3.4"`; `npm audit` в `web/` показывал **CRITICAL** GHSA-p4f5-76q4-ffq7 («Vite: Network-exposed development server permits remote code execution»), исправлено в vite 8.4.4. Токен не трогал прод-зависимость (`@tma.js/sdk`).

## Изменения
- `web/package.json`: `vite` 8.3.4 → **8.4.4** (точный пин, без каре), остальные зависимости не менялись (`playwright 1.66.0`, `@tma.js/sdk 3.3.0`).
- `web/package-lock.json`: пересобран через `npm install` + `npm install --package-lock-only` (npm обновил только узел vite и его подзависимости).

## Результаты (живьём, worktree)
- `npm audit` (web/) → **found 0 vulnerabilities** (до: 1 critical, vite 8.3.0–8.3.6)
- `npm test` → **453/453 pass** (node --test test/)
- `npm run build` → OK (`vite v8.4.4`, dist: index.html 1.84 kB, index-CXmU1YE6.css 35.32 kB, index-EevCUgQz.js 206.63 kB; sw.js abf7942d250fdcc0)
- `npm run test:e2e` → **23/23** (offline, PWA, feedback entry)
- Node: v26.8.1 (engines >=22 OK), playwright 1.66.0 — совместимость подтверждена прогоном e2e.

## CI / мерж
- Ветка запушена: `planner/t_df3e574a-...` (afc59f2 WIP-снимок сторожа + npm-изменения).
- Мерж в `main` `--no-ff`: merge `cae3b1a` (de700a4 → cae3b1a), push `origin/main`.
- CI run 50592540895 (CI, head cae3b1a) — **completed/success**. Security run 50592540880 (head cae3b1a) — **completed/success**.
