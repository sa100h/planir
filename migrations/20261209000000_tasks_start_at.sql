-- R1 · backend: поле start_at в задачах (ТЗ редизайна Mini App §3.4).
-- Старт задачи (необязательно): «когда начнём». NULL — старт не задан.
ALTER TABLE tasks ADD COLUMN start_at TIMESTAMPTZ NULL;
