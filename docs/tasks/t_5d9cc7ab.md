# P10-T9 · Реестр образов: публикация по тегу и пиннинг по digest

## Что сделано

1. **deploy.yml** — реестр GHCR (`ghcr.io/sa100h/planner`, решение владельца
   2026-12-09):
   - `permissions: packages: write` (+ `contents: read`);
   - login в GHCR встроенным `GITHUB_TOKEN` (`docker login ghcr.io -u ${{ github.actor }} --password-stdin`), секретов `REGISTRY_USER`/`REGISTRY_TOKEN` не нужно;
   - теги `<version>` (без `v`-префикса, например `0.2.0`) и `sha-<short>` (`GITHUB_SHA::7`);
   - digest печатается в `GITHUB_STEP_SUMMARY` и outputs (`digest`, `sha_tag`).
2. **deploy/prod/compose.yaml** — `registry.example/plansrv` →
   `ghcr.io/sa100h/planner` (3 сервиса `migrate`/`app`/`jobs`, строка 32/47/107).
   Digest остаётся заглушкой `@sha256:PLACEHOLDER_DIGEST_APP` — реальный
   digest появляется только после успешного workflow-прогона по тегу (см. ниже).
3. **docs/ops/deploy.md** — §3 переписан: digest из `GITHUB_STEP_SUMMARY`,
   забор образа на прод-хосте `podman pull ghcr.io/sa100h/planner@sha256:<digest>`;
   §4 переписан: забор по digest → migrate → up → проверка; §7 (откат) —
   grep теперь по `image: ghcr.io/sa100h/planner`.
4. **deploy/hardening.md** — примеры `podman push/inspect` обновлены до GHCR
   (правило digest-фиксации без изменений).

## Проверки, которые выполнены

```
$ docker compose -f deploy/prod/compose.yaml config >/dev/null
base OK
$ docker compose --profile monitoring -f deploy/prod/compose.yaml config >/dev/null
monitoring OK
$ python3 -c "import yaml; yaml.safe_load(open('.github/workflows/deploy.yml'))"
yaml ok, jobs: ['build-and-push']
```

(Docker здесь — shim на podman 5.7.0; `docker compose` = podman-compose 1.5.0.)

## Не сделано / не проверено (честно)

Обязательный этап «workflow-прогон по тегу публикует образ, digest совпадает
с напечатанным» **не выполнен и не может быть выполнен в этой карте**:

- Публикация идёт по тегу `v0.2.0`, а тег заводит карта **R7** (child `t_4436f18f`,
  точка 5 уже есть: аннотированный тег `v0.2.0`). Workflow-прогон, запущенный
  вручную здесь, опубликовал бы образ до релиза.
- Digest в `compose.yaml` остаётся заглушкой до прогона и сверки.
- Проверки на прод-хосте (`podman pull`, `server --version`, `trivy`) — нет
  прод-хоста; прод — отдельная карта R8.

Эти пункты принадлежат R7 (публикация + digest в карту) и R8 (деплой) и не
моются в эту карту. Приёмка этой карты: файловая часть + валидность compose.

## Команды и результаты

```
$ sed -n '51,60p' docs/ops/deploy.md   # §3 проверен
# digest берётся из GITHUB_STEP_SUMMARY; @PLACEHOLDER остаются
```
