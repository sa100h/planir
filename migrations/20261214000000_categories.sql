-- 0.4.1 · Категории пользователя (справочник имён тегов).
--
-- Категории — сущность, принадлежащая пользователю: `categories.user_id`.
-- Из них берутся имена в форме редактирования и списке (сейчас тег задачи —
-- строковый слаг в массиве `tasks.tags`; справочник — мост к будущим
-- пользовательским категориям, см. отчёт docs/tasks/0.4.1.md).
-- Таблица заполняется из текущих тегов существующих задач, чтобы именами
-- работать сразу, без миграции данных.

CREATE TABLE IF NOT EXISTS categories (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 50),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, name)
);

CREATE INDEX IF NOT EXISTS categories_user ON categories (user_id);

-- Задел: заведём категории из существующих тегов (только непустые).
INSERT INTO categories (user_id, name)
SELECT DISTINCT t.user_id, trim(tag)
FROM tasks t
CROSS JOIN LATERAL unnest(t.tags) AS tag
WHERE trim(tag) <> ''
ON CONFLICT (user_id, name) DO NOTHING;
