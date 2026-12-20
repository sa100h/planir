//! Категории (теги) экрана редактирования задачи (0.6.6-5): справочник
//! `GET /categories` + теги задачи, которых нет в справочнике (чтобы их
//! можно было снять). Вынесено из `createTaskEditSheet`.

import { el } from './dom.js';

/** Очистка тегов: тримминг, дедупликация, только строки. */
export function cleanTags(tags) {
  if (!Array.isArray(tags)) return [];
  const seen = new Set();
  const out = [];
  for (const tag of tags) {
    if (typeof tag !== 'string') continue;
    const name = tag.trim();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    out.push(name);
  }
  return out;
}

/**
 * Собрать поле «Категория».
 *
 * @param {object} deps
 * @param {object} deps.values текущий черновик.
 * @param {(name: string, value: any) => void} deps.setField обновить черновик.
 * @param {Array} deps.categories справочник категорий (опционально).
 * @param {(name: string) => HTMLElement|null} deps.fieldError ошибка по полю.
 */
export function createTagsField({ values, setField, categories = [], fieldError }) {
  const tagNames = new Set(cleanTags(values.tags));
  const categoryNames = new Set();
  for (const category of Array.isArray(categories) ? categories : []) {
    if (category && typeof category.name === 'string' && category.name.trim()) {
      categoryNames.add(category.name.trim());
    }
  }
  const extraTags = cleanTags(values.tags).filter((name) => !categoryNames.has(name));
  const effectiveNames = [
    ...[...categoryNames].sort((a, b) => a.localeCompare(b, 'ru')),
    ...extraTags.sort((a, b) => a.localeCompare(b, 'ru')),
  ];

  return el('div', {
    className: 'sheet-field',
    children: [
      el('span', { className: 'sheet-field-label', text: 'Категория' }),
      el('div', {
        className: 'sheet-tags',
        attrs: { role: 'group', 'aria-label': 'Категории' },
        children:
          effectiveNames.length === 0
            ? [el('span', { className: 'sheet-tags-empty', text: 'В справочнике нет категорий' })]
            : effectiveNames.map((name) => {
                const checked = tagNames.has(name);
                const checkbox = el('input', {
                  className: 'sheet-tag-checkbox',
                  attrs: { type: 'checkbox', name: 'tags', value: name },
                  on: {
                    change: () => {
                      const next = new Set(cleanTags(values.tags));
                      if (checkbox.checked) next.add(name);
                      else next.delete(name);
                      setField('tags', [...next]);
                    },
                  },
                });
                checkbox.checked = checked;
                return el('label', {
                  className: 'sheet-tag',
                  children: [checkbox, el('span', { text: name })],
                });
              }),
      }),
      fieldError('tags'),
    ],
  });
}
