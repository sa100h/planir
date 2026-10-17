-- P2-T2b · полнотекстовый поиск задач (generated-столбец search + GIN-индекс).
--
-- Источник требований: docs/tasks/P2-T2.md, раздел «Ограничения и незакрытые пункты»
-- (пункт про q: 4.7 мс на 1000 задач через position(lower(...))).
--
-- Заменяет поиск подстроки на полнотекстовый:
--   - generated-столбец `search` — tsvector по заголовку и описанию (russian);
--   - GIN-индекс по `search` для `@@`-сравнения.
--
-- Все идентификаторы в DDL зафиксированы в ТЗ; никакой сборки запросов строкой.

ALTER TABLE tasks
  ADD COLUMN search TSVECTOR
  GENERATED ALWAYS AS (
    to_tsvector('russian', coalesce(title, '') || ' ' || coalesce(description, ''))
  ) STORED;

CREATE INDEX tasks_search_fts ON tasks USING GIN (search);
