-- P4-T2 · приём аудио: чем закончилось сохранение объекта в приватном хранилище.
-- STT и разбор — P4-T3…P4-T5; здесь только факт принятого файла.
-- Ключ идемпотентности — `file_unique_id` из апдейта Telegram: повторная
-- доставка того же файла не создаёт второй объект и вторую задачу `voice.process`.

CREATE TABLE voice_uploads (
  id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id        UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  tg_user_id     BIGINT NOT NULL,
  object_key     TEXT NOT NULL,            -- audio/{user_id}/{uuid}.{ext}
  mime_type      TEXT NOT NULL,
  size_bytes     BIGINT NOT NULL CHECK (size_bytes >= 0),
  duration_secs  INT NOT NULL CHECK (duration_secs >= 0),
  file_unique_id TEXT NOT NULL,
  created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT voice_uploads_unique_file UNIQUE (file_unique_id)
);

CREATE INDEX voice_uploads_user ON voice_uploads (user_id, created_at DESC);
