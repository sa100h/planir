//! Чистые помощники экрана входа (0.6.6-5): форматирование кода, определение
//! названия устройства, классификация статуса, наводнение `poll_interval` в мс
//! и сборка deep link. Без DOM и без состояния контроллера.

import { buildDeepLink } from '../../lib/pending-login.js';

export const DEFAULT_POLL_MS = 2000;
export const DEFAULT_EXPIRES_MS = 10 * 60 * 1000;
export const MAX_POLL_MS = 30 * 1000;
export const MIN_POLL_MS = 250;

/** «482913» → «482 913». */
export function formatCode(code) {
  const digits = String(code ?? '').replace(/\D/g, '');
  if (digits.length < 4) return digits;
  return `${digits.slice(0, 3)} ${digits.slice(3)}`;
}

/** Название устройства из user-agent («iOS · Safari», «Android · Chrome»). */
export function deriveDeviceName(nav) {
  const ua = String(nav?.userAgent ?? '');
  let os = null;
  if (/iPhone|iPad|iPod/i.test(ua)) os = 'iOS';
  else if (/Android/i.test(ua)) os = 'Android';
  else if (/Mac OS X/i.test(ua)) os = 'macOS';
  else if (/Windows/i.test(ua)) os = 'Windows';
  else if (/Linux/i.test(ua)) os = 'Linux';
  let browser = null;
  if (/Edg\//i.test(ua)) browser = 'Edge';
  else if (/OPR\//i.test(ua)) browser = 'Opera';
  else if (/Chrome\//i.test(ua)) browser = 'Chrome';
  else if (/Firefox\//i.test(ua)) browser = 'Firefox';
  else if (/Safari\//i.test(ua)) browser = 'Safari';
  if (os && browser) return `${os} · ${browser}`;
  if (os) return os;
  if (browser) return browser;
  return 'Устройство';
}

/** Классифицировать статус из `GET /auth/pwa/status`. */
export function classifyStatus(status) {
  switch (status) {
    case 'pending':
      return { kind: 'pending', message: 'Ожидаем подтверждение…' };
    case 'approved':
      return { kind: 'approved', message: 'Вход подтверждён. Переходим…' };
    case 'rejected':
      return { kind: 'rejected', message: 'Вход отменён. Попробовать снова' };
    case 'expired':
      return { kind: 'expired', message: 'Код устарел. Получить новый' };
    case 'consumed':
      // Токен уже был отдан второму запросу (гонка двух опросов). Показываем
      // как устаревший код — пользователь создаёт новый запрос.
      return { kind: 'stale', message: 'Код устарел. Получить новый' };
    default:
      return { kind: 'error', message: 'Неизвестный статус ответа. Попробовать снова.' };
  }
}

export function clampPollMs(interval) {
  const seconds = Number(interval);
  if (!Number.isFinite(seconds) || seconds <= 0) return DEFAULT_POLL_MS;
  return Math.min(Math.max(seconds * 1000, MIN_POLL_MS), MAX_POLL_MS);
}

/** Собрать deep link заявки; запасной вариант — deep link сервера. */
export function buildLink(requestId, botUsername, fallbackDeepLink, isStandalone) {
  const tg = buildDeepLink({ requestId, botUsername, standalone: isStandalone });
  if (tg) return tg;
  // Запасной вариант — глубокую ссылку сервера (если она есть).
  if (fallbackDeepLink) return fallbackDeepLink;
  if (!isStandalone && botUsername) {
    // Тот же https-путь, но на случай, если buildDeepLink отказал.
    return buildDeepLink({ requestId, botUsername, standalone: false });
  }
  return null;
}
