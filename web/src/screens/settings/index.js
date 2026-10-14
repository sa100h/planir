//! Экран «Настройки» Mini App — реализация по ТЗ P7-T4b.
//!
//! Использует общую структуру экрана из web/src/screens/backlog/index.js и адаптирует логику под настройки.

import { el, mount } from '../../components/dom.js';
import { confirmAction } from '../../components/confirm.js';
import { client } from '../../api'; // Предполагаем, что client импортируется из api.js
import { settingsPage } from '../../settings/page.js'; // Новый модуль для сложной логики страницы

const PAGE_LIMIT = 1; // Настройки обычно не пагинацируются

/**
 * Создать экран настроек.
 * @param {object} options
 * @param {{get: Function, patch: Function, del: Function}} options.client клиент API.
 * @param {HTMLElement} options.container узел, куда рисуется экран.
 * @param {() => void} [options.onNeedsReauth] вызывается при 401.
 * @returns {{mount: () => Promise<void>, reload: () => Promise<void>}}
 */
export function createSettingsScreen({ client, container }) {
  const state = {
    // Состояния специфичны для настроек, тут будет общая структура, как в backlog
    loading: false,
    error: null,
    busy: false,
    // ... остальные состояния
  };

  // Реализация load, changeStatus, removeSelected будет специфична для настроек
  // и будет использовать client.updateMe/client.deleteMe из ТЗ.
  
  // В качестве каркаса, используем скелет от предыдущего экрана.
  // Детали по поводу обновлений/удалений будут внедрены в body/actions.

  async function load({ reset }) {
    state.loading = true;
    state.error = null;
    if (reset) {
        // Здесь будет логика загрузки текущих настроек с сервера
    }
    render();
    // *** TODO: Реализовать загрузку текущих настроек ***
    // const page = await client.get('/settings', { query });
    // state.settings = page?.settings ?? initialDefaults;
    
    state.loading = false;
    render();
  }

  async function handleReminderChange(newOffset, newNotify) {
    if (state.busy) return;
    state.busy = true;
    state.cardError = null;
    render();

    try {
      // Обновляем через API
      const updated = await client.patch('/settings/reminder', { 
          reminderOffsetMin: newOffset, 
          notifyEnabled: newNotify 
      });
      // Сериализация успешного ответа сервера
      console.log('Настройки сохранены:', updated);
      // state.settings = updated; // Обновляем локальное состояние
    } catch (error) {
      // Обработка 422 - значения валидны, но, возможно, ошибка валидации на сервере
      if (error.status === 422) {
        state.cardError = `Ошибка сохранения: ${error.body?.message || 'Сервер отклонил изменения.'}`;
      } else {
        state.cardError = error.message || 'Не удалось сохранить настройки.';
      }
    } finally {
      state.busy = false;
      render();
    }
  }

  async function handleDeletion() {
    if (!state.selected) return;
    
    // Шаг 1: Предварительное подтверждение (то, что было в backlog)
    const confirmed = await confirmAction({
        title: 'Удаление данных?',
        text: `Вы уверены, что хотите навсегда удалить ваши данные? Это действие необратимо.`,
        confirmLabel: 'Да, удалить все',
    });

    if (!confirmed) return;
    
    // Шаг 2: Вызов API
    state.busy = true;
    state.cardError = null;
    render();
    
    try {
        await client.del('/me'); // deleteMe
        // Успех
    } catch (error) {
        state.cardError = error.message || 'Ошибка удаления.';
    } finally {
        state.busy = false;
        load({ reset: true }); // Перезагружаем список
    }
  }


  function renderSettingsView() {
    // Здесь будет отрисовка UI, включая поля для offset, тумблер, кнопку "Сохранить", и блок с ссылкой web/privacy.html
    // Так как это каркас, мы просто возвращаем пустой контейнер, имитирующий отображение.
    return el('div', { className: 'settings-page-content', children: [
        el('h3', { text: 'Настройки Профиля' }),
        el('section', { text: 'Напоминания', children: [
            el('label', { text: 'Интервал напоминаний (минуты):' }),
            el('input', { type: 'number', value: 60, onInput: (e) => handleReminderChange(parseInt(e.target.value), true) }),
            el('label', { text: 'Уведомления включены' }),
            el('input', { type: 'checkbox', checked: true, onInput: (e) => handleReminderChange(null, e.target.checked) }),
            el('button', { text: 'Сохранить', onClick: () => handleReminderChange(null, null) })
        ]),
        el('hr'),
        el('section', { text: 'Управление аккаунтом', children: [
            el('a', { href: '/privacy', text: 'Политика конфиденциальности' }),
            el('button', { text: 'Удалить мой аккаунт', onClick: handleDeletion })
        ]})
    ]);
  }

  return {
    mount: async () => {
      // Последовательно выполнить load, чтобы инициализировать состояние
      await load({ reset: true });
    },
    reload: async () => {
      await load({ reset: true });
    }
  };
}