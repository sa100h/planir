// web/src/screens/settings/devices-section.js
// Секция «Устройства» PWA (0.6.6-4): формат времени и построение секции.
// Вынесено из index.js, чтобы createSettingsScreen оставался контроллером
// (состояние + действия), а не рос до 400+ строк. Тексты/классы — как раньше.

import { el } from '../../components/dom.js';

/** Форматирует дату устройства для секции «Устройства»; '' — невалидно/пусто. */
export function formatDeviceTime(iso) {
  if (!iso) {
    return '';
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return '';
  }
  return new Intl.DateTimeFormat('ru-RU', {
    day: 'numeric',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(date);
}

/** Секция «Устройства»: PWA-only, иначе — подсказка, а не список. */
export function renderDevicesSection({ state, standalone, message, onLogout, onRevoke }) {
  if (!standalone) {
    return el('section', {
      className: 'section',
      children: [
        el('h3', { text: 'Устройства' }),
        el('p', {
          className: 'state-hint',
          text: 'Устройства появляются после входа из приложения.',
        }),
      ],
    });
  }
  if (state.devicesLoading) {
    return el('section', {
      className: 'section',
      children: [
        el('h3', { text: 'Устройства' }),
        el('p', { className: 'state-hint', text: 'Загружаем устройства…' }),
      ],
    });
  }
  if (state.devicesError) {
    return el('section', {
      className: 'section',
      children: [
        el('h3', { text: 'Устройства' }),
        el('p', { className: 'state-hint', text: message(state.devicesError) }),
      ],
    });
  }
  if (state.devices.length === 0) {
    return el('section', {
      className: 'section',
      children: [
        el('h3', { text: 'Устройства' }),
        el('p', { className: 'state-hint', text: 'Нет активных устройств.' }),
      ],
    });
  }
  const rows = state.devices.map((device) => {
    const isCurrent = Boolean(device?.current);
    return el('div', {
      className: 'device-row',
      attrs: { 'data-role': 'device', 'data-id': String(device?.id ?? '') },
      children: [
        el('div', {
          className: 'device-meta',
          children: [
            el('p', { className: 'device-name', text: String(device?.device_name ?? '(без имени)') }),
            el('p', {
              className: 'device-seen state-hint',
              text: `Последний вход: ${formatDeviceTime(device?.last_seen_at) || formatDeviceTime(device?.created_at) || '—'}`,
            }),
          ],
        }),
        isCurrent
          ? el('div', {
              className: 'device-current-row',
              children: [
                el('span', { className: 'device-badge', text: 'Это устройство' }),
                el('button', {
                  className: 'button button-ghost',
                  text: 'Выйти',
                  attrs: { type: 'button', 'data-role': 'logout' },
                  on: { click: () => onLogout() },
                }),
              ],
            })
          : el('button', {
              className: 'button button-ghost',
              text: 'Отозвать',
              attrs: { type: 'button', 'data-role': 'revoke', 'data-id': String(device?.id ?? '') },
              on: { click: () => onRevoke(device?.id) },
            }),
      ],
    });
  });
  return el('section', {
    className: 'section',
    children: [
      el('h3', { text: 'Устройства' }),
      ...(state.devicesNotice
        ? [
            el('p', {
              className: state.devicesNotice.kind === 'error' ? 'state state-error' : 'state state-loading',
              text: state.devicesNotice.text,
              attrs: { role: state.devicesNotice.kind === 'error' ? 'alert' : 'status' },
            }),
          ]
        : []),
      ...rows,
    ],
  });
}

/**
 * Загрузить список устройств (только standalone — вне PWA список пуст).
 * Вынесено из контроллера: состояние и рендер — через аргументы.
 */
export async function loadDevicesList({ state, client, standalone, render }) {
  if (!standalone) {
    state.devices = [];
    return;
  }
  state.devicesLoading = true;
  state.devicesError = null;
  render();
  try {
    const data = await client.listDevices();
    state.devices = Array.isArray(data?.devices) ? data.devices : [];
  } catch (error) {
    state.devicesError = error;
    state.devices = [];
  } finally {
    state.devicesLoading = false;
  }
}
