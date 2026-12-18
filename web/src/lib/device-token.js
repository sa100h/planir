//! Устройство (Bearer-токен PWA, ТЗ §3.2): ключ `planir.device_token` и
//! чтение/запись/очистка в `localStorage`.
//!
//! Общая точка для экрана входа (`screens/login/index.js`) и оболочки
//! (`tma.js`): оба должны писать в один ключ, иначе «Выйти» продержит
//! токен у следующего пользователя.

export const DEVICE_TOKEN_KEY = 'planir.device_token';

export function getDeviceToken() {
  try {
    const token = globalThis.localStorage?.getItem(DEVICE_TOKEN_KEY);
    return token || null;
  } catch {
    return null;
  }
}

/** Сохранить токен устройства (бросает в private mode — ловится вызывающим). */
export function setDeviceToken(token) {
  try {
    globalThis.localStorage?.setItem(DEVICE_TOKEN_KEY, token);
    return true;
  } catch {
    return false;
  }
}

export function clearDeviceToken() {
  try {
    globalThis.localStorage?.removeItem(DEVICE_TOKEN_KEY);
  } catch {
    // Приватный режим — ничего не роняем.
  }
}
