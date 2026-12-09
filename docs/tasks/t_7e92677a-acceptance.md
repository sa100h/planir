# t_7e92677a · P10-T2 · приёмка (приёмщик): образ без костыля, живой upload

Дата: 2026-12-09. Приёмка выполнена **на живом стенде `prod-host`** (prod-host,
192.0.2.10), не по словам исполнителя. Все четыре пункта карты подтверждены
независимыми прогонами. **Вердикт: ПРИНЯТО (все 4/4).**

Проверяемая ветка исполнителя: `planner/t_f0272667-p10-t2-ca--runtime--s3-https`
(commit `9d166ca`), live-контура — образ `localhost/plansrv:test`.

## 1. `podman inspect` образа: CA-бандл без `-v` монтажа — OK

```
$ podman run --rm --entrypoint test localhost/plansrv:test -f /etc/ssl/certs/ca-certificates.crt
FILE-PRESENT-IN-IMAGE
$ podman run --rm --entrypoint wc localhost/plansrv:test -l /etc/ssl/certs/ca-certificates.crt
3657 /etc/ssl/certs/ca-certificates.crt
```

- Образ: `96dcfec09c1e1fa068bc0d306ab3625690304317892f9f8e4cafec617c3937fa`,
  собран `2026-12-08 22:54:53.275876448 +0000 UTC`.
- Оба запущенных контейнера гонят ровно этот образ:
  `podman inspect planner-app/planner-jobs --format '{{.Image}}'` → `96dcfec09c1e…`.
- Монтая живых контейнеров — только лог-том, CA-монтажа нет:
  `planner-app` и `planner-jobs`: единственный Mount = volume `planner-logs` →
  `/var/log/planner` (nosuid,nodev,rbind).

## 2. Юниты: строки `ca-certificates.crt` больше нет — OK

```
$ grep -rn "ca-certificates.crt" ~/.config/containers/systemd/
/home/dev/.config/containers/systemd/planner-app.container.bak-ca-2026-12-08:13:Volume=/etc/ssl/certs/ca-certificates.crt:/etc/ssl/certs/ca-certificates.crt:ro
/home/dev/.config/containers/systemd/planner-jobs.container.bak-ca-2026-12-08:13:Volume=/etc/ssl/certs/ca-certificates.crt:/etc/ssl/certs/ca-certificates.crt:ro
```

- Активные юниты чисты: `planner-app.container` и `planner-jobs.container`
  содержат только `Volume=planner-logs:/var/log/planner` (строка 12 в каждом).
- Две совпадения — в файлах **бэкапов** `*.bak-ca-2026-12-08`, сделанных перед
  правкой (сознательное сохранение старой версии, не активные юниты, systemd
  их не грузит). Не блокирует.

## 3. Живой прогон: POST /api/v1/voice → 201, voice.process = done — OK

Прогнан `/tmp/voice_e2e_probe.py` на хосте (подписанный initData для
TG_ID 100000001, токен читался скриптом из `~/planner-deploy/planner.env`
только на хосте, в вывод не попадает), фикстура
`/home/dev/planner/deploy/fixtures/ru-smoke.mp3`:

```
POST /api/v1/voice -> 201 {"id":"3f4da4c1-89bf-4a63-9bb3-f7cb83688502"}
время ответа: 0.14 с

-- очередь --
voice.process|done|1|{"job_id": "probe-1796780875", "mime_type": "audio/mpeg", "upload_id": "3f4da4c1-89bf-4a63…
```

- Строка заплеса в БД (проверка своим запросом):
  `id=3f4da4c1-…`, `tg_user_id=100000001`, `object_key=audio/13bd909c-…/3f4da4c1-….mp3`,
  `size_bytes=23472`, `created_at=2026-12-09 01:47:55+00`.
- Задача `voice.process` по этому заплесу (`job_id=probe-1796780875`,
  `upload_id=3f4da4c1-…`) — `done`, attempts=1, без повторов.
- S3-хранилище подключено новым контейнером без CA-ошибок:
  `planner-app` 2026-12-08T22:55:33.997Z и `planner-jobs` 22:55:34.026Z
  (journal `--since 01:55:30`).

Замечание (не дефект приёмки): psql-секция скрипта `voice_uploads` выдаёт
`ERROR: column "status" does not exist` (и `key`) — в реальной схеме колонки
`object_key`, статусной колонки в `voice_uploads` нет. Критерий «201 + done»
подтверждён строкой очереди; скрипт стоит поправить, чтобы следующий приёмщик
не видел ошибку в выводе.

## 4. В логе нет `no native root CA certificates found!` — OK

- journal после рестарта:
  `journalctl --user -u planner-app.service -u planner-jobs.service --since "2026-12-09 01:50:00" | grep -i "native root\|ca-certificates"`
  → совпадений нет (exit 1).
- Текущий файл `planner.log.2026-12-09` → совпадений нет (exit 1).
- В `planner.log.2026-12-08` эти строки есть ровно в 2 местах, и обе —
  **старый образ** до фикса:
  `{"level":"warn","message":"no native root CA certificates found!","target":"aws_smithy_http_client::client::tls::rustls_provider::build_connector","timestamp":"2026-12-08T11:54:17.02…+00:00"}`
  (строки 725 и 732; рестарт — 22:55:33 UTC). После рестарта таких строк нет.
- Сервисы: `planner-app.service` и `planner-jobs.service` —
  `active (running) since Wed 2026-12-09 01:55:33 +03`.

## Side-эффекты живого прогона

- Новый заплес `3f4da4c1-…` (23 472 Б) в `voice_uploads` + S3-объект
  `audio/…/3f4da4c1-….mp3`, задача `voice.process` (done) и pending-подтверждение
  на имя TG_ID 100000001 (пользователь получит «голосовое ждёт подтверждения» —
  артефакт smoke-прогона; чистка — отдельно, как и на предыдущих приёмах).

## Замечания (не блокируют)

1. Присутствие в бэкапах `*.bak-ca-2026-12-08` — ожидаемо; при дословном grep
   по всей директории они и ловятся.
2. Прогон скрипта лежит в `/tmp/voice_e2e_probe.py` (на карте указано
   `~/voice_e2e_probe.py`); `/tmp` — volatile.
3. Нераскрытая мелочь из ревью t_15f8a39f: строка 21 `docs/tasks/P10-T2.md`
   (image id `4249154f5015…` в build-логе) не совпадает с реальным образом
   `96dcfec09c1e…` — docs-only, ветка t_f0272667 ещё не слита в main.
