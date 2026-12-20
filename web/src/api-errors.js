//! Буфер последних ошибок транспорта (0.6.6-5): только статус, путь и время.
//! Без тел запросов/ответов и персональных данных — только то, что нужно
//! для диагностики, и не больше 3 записей (кольцевой буфер).

export function createErrorBuffer() {
  const recentErrors = [];

  function recordRecentError(path, status) {
    const value = String(path ?? '').trim();
    if (!value) {
      return;
    }
    recentErrors.push({ status: Number.isInteger(status) ? status : 0, path: value, at: new Date().toISOString() });
    while (recentErrors.length > 3) {
      recentErrors.shift();
    }
  }

  function recentErrorsList() {
    // Копия массива — вызывающий код не может испортить буфер.
    return recentErrors.map((entry) => ({ ...entry }));
  }

  return { recentErrors: recentErrorsList, recordRecentError };
}
