-- 0.7.3 · Пользовательские приоритеты (две категории: например, «дорого» и
-- «рискованно»). Значения задач привязываются к стабильным `category_id`,
-- а не к именам: переименование категории ничего не меняет.
--
-- 1) таблица категорий `user_priorities` — ровно две строки на пользователя
--    (позиции 0 и 1), по умолчанию «срочно» / «важно»;
-- 2) таблица связей `task_priority_values` — значение (is_set) по категории
--    для каждой задачи;
-- 3) сид дефолтов для всех существующих пользователей;
-- 4) обратная запись значений задач из старого целого `priority`
--    (0→true/true, 1→false/true, 2→true/false, 3→false/false).
--
-- `tasks.priority` НЕ дропать в 0.7.3 — сохраняется как deprecated заглушка
-- для старых клиентов (см. docs/tasks/0.7.3.md).

CREATE TABLE IF NOT EXISTS user_priorities (
    id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id        UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    position       SMALLINT NOT NULL CHECK (position IN (0, 1)),
    name           TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 40),
    negative_name  TEXT NOT NULL CHECK (char_length(btrim(negative_name)) BETWEEN 1 AND 40),
    is_active      BOOLEAN NOT NULL DEFAULT TRUE,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, position)
);

CREATE INDEX IF NOT EXISTS user_priorities_user ON user_priorities (user_id);

CREATE TABLE IF NOT EXISTS task_priority_values (
    task_id      UUID NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    category_id  UUID NOT NULL REFERENCES user_priorities(id) ON DELETE CASCADE,
    is_set       BOOLEAN NOT NULL DEFAULT TRUE,
    PRIMARY KEY (task_id, category_id)
);

CREATE INDEX IF NOT EXISTS task_priority_values_task ON task_priority_values (task_id);
CREATE INDEX IF NOT EXISTS task_priority_values_category ON task_priority_values (category_id);

-- 3) сид дефолтов для всех существующих пользователей (идемпотентно).
INSERT INTO user_priorities (user_id, position, name, negative_name, is_active)
SELECT u.id, 0, 'срочно', 'не срочно', TRUE FROM users u
ON CONFLICT (user_id, position) DO NOTHING;

INSERT INTO user_priorities (user_id, position, name, negative_name, is_active)
SELECT u.id, 1, 'важно', 'не важно', TRUE FROM users u
ON CONFLICT (user_id, position) DO NOTHING;

-- 4) обратная запись значений задач из старого целого приоритета.
--    position 0 (срочно): priority 0 или 2 → true; иначе false.
--    position 1 (важно):  priority 0 или 1 → true; иначе false.
INSERT INTO task_priority_values (task_id, category_id, is_set)
SELECT t.id, p.id, (t.priority IN (0, 2))
FROM tasks t
JOIN user_priorities p ON p.user_id = t.user_id AND p.position = 0
ON CONFLICT (task_id, category_id) DO NOTHING;

INSERT INTO task_priority_values (task_id, category_id, is_set)
SELECT t.id, p.id, (t.priority IN (0, 1))
FROM tasks t
JOIN user_priorities p ON p.user_id = t.user_id AND p.position = 1
ON CONFLICT (task_id, category_id) DO NOTHING;
