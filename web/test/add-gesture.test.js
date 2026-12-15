// R6 — жесты кнопки «+»: чистые переходы конечного автомата.
//
// `createGestureCore` не знает о DOM и таймерах: испытания только про
// порядок состояний. `attachAddGesture` (DOM, таймеры, вибрация) покрывается
// интеграционными тестами ниже с заглушками `MediaRecorder`/`navigator.mediaDevices`
// (без jsdom — новой зависимости не добавляем).

import test from 'node:test';
import assert from 'node:assert/strict';
import { mock } from 'node:test';

import {
  createGestureCore,
  attachAddGesture,
  HOLD_MS,
  LOCK_DELTA_Y,
  CANCEL_DELTA_X,
  ICON_PLUS,
  ICON_MIC,
  ICON_LOCK,
} from '../src/components/add-gesture.js';

// --- Минимальная модель DOM (как в components.test.js): renderIcon собирает
// --- SVG через el()/createElementNS, нужен глобальный document.
class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.childNodes = [];
    this._text = null;
  }
  get firstChild() {
    return this.childNodes[0] ?? null;
  }
  append(...nodes) {
    for (const node of nodes) {
      if (node) this.childNodes.push(node);
    }
    return this;
  }
  removeChild(child) {
    const i = this.childNodes.indexOf(child);
    if (i !== -1) this.childNodes.splice(i, 1);
    return child;
  }
  setAttribute(name, value) {
    this.attributes.set(name, String(value));
  }
  getAttribute(name) {
    return this.attributes.get(name);
  }
  addEventListener() {}
  removeEventListener() {}
  set textContent(v) {
    this._text = String(v);
    this.childNodes = [];
  }
  get textContent() {
    let out = this._text ?? '';
    for (const child of this.childNodes) out += child.textContent;
    return out;
  }
}

globalThis.document ??= { createElement: (tag) => new TestNode(tag) };

/** Элемент кнопки + иконка внутри: { btn, svg(id) } */
function assertSvgIcon(btn, expectedId) {
  const svg = (btn._children ?? []).find((n) => n && n.tag === 'svg');
  assert.ok(svg, 'кнопка должна содержать SVG-иконку');
  assert.equal(svg.getAttribute('viewBox'), '0 0 24 24');
  assert.equal(svg.getAttribute('data-icon'), expectedId);
  return svg;
}

const X0 = 200;
const Y0 = 300;

test('константы ТЗ: 500 мс удержание, 36 px свайп, значки', () => {
  assert.equal(HOLD_MS, 500);
  assert.equal(LOCK_DELTA_Y, 36);
  assert.equal(CANCEL_DELTA_X, 36);
  assert.equal(ICON_PLUS, 'plus');
  assert.equal(ICON_MIC, 'mic');
  assert.equal(ICON_LOCK, 'lock');
});

test('тап (< 500 мс): down → up в holding, возвращаемся в idle', () => {
  const core = createGestureCore();
  assert.equal(core.state, 'idle');

  const start = core.down(X0, Y0);
  assert.equal(start.action, 'startTimer');
  assert.equal(start.holdMs, 500);
  assert.equal(core.state, 'holding');

  const up = core.up();
  assert.equal(up.action, 'tap');
  assert.equal(core.state, 'idle');
});

test('удержание >= 500 мс: таймер сработал → recording', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  assert.equal(core.state, 'holding');

  const fired = core.timerFire();
  assert.equal(fired.action, 'recording');
  assert.equal(core.state, 'recording');
});

test('удержание: отмена тапа до таймера — не recording', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  assert.equal(core.state, 'holding');

  const up = core.up();
  assert.equal(up.action, 'tap');
  assert.equal(core.state, 'idle');

  // Раньше срабатывание таймера после тапа ничего не должно дать дважды.
  assert.equal(core.timerFire().action, 'ignore');
});

test('повторный down в holding перезапускает таймер', () => {
  const core = createGestureCore();
  const first = core.down(X0, Y0);
  assert.equal(first.action, 'startTimer');

  const second = core.down(X0 + 30, Y0 + 30);
  assert.equal(second.action, 'startTimer');
  assert.equal(second.holdMs, 500);
  assert.equal(core.state, 'holding');
});

test('свайп вверх в recording фиксирует запись (locked)', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  core.timerFire();
  assert.equal(core.state, 'recording');

  // Менее 36 px — не фиксация.
  assert.equal(core.move(X0, Y0 - 20).action, 'ignore');
  assert.equal(core.state, 'recording');

  // 36 px вверх — фиксация.
  assert.equal(core.move(X0, Y0 - 40).action, 'locked');
  assert.equal(core.state, 'locked');
});

test('свайп вниз не фиксирует запись', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  core.timerFire();

  assert.equal(core.move(X0, Y0 + 100).action, 'ignore');
  assert.equal(core.state, 'recording');
});

test('свайп влево ≥ порога отменяет запись (cancel → idle)', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  core.timerFire();
  assert.equal(core.state, 'recording');

  // Менее порога — игнорируем.
  assert.equal(core.move(X0 - 20, Y0).action, 'ignore');
  assert.equal(core.state, 'recording');

  // 40 px влево — отмена.
  const canceled = core.move(X0 - 40, Y0);
  assert.equal(canceled.action, 'cancel');
  assert.equal(core.state, 'idle');
});

test('свайп вправо не отменяет и не фиксирует', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  core.timerFire();

  assert.equal(core.move(X0 + 60, Y0).action, 'ignore');
  assert.equal(core.state, 'recording');
});

test('диагональ: горизонталь → отмена, вертикаль → фиксация', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  core.timerFire();

  // |dx| = 40 > |dy| = 30 — горизонталь, отмена.
  assert.equal(core.move(X0 - 40, Y0 - 30).action, 'cancel');
  assert.equal(core.state, 'idle');

  const core2 = createGestureCore();
  core2.down(X0, Y0);
  core2.timerFire();

  // |dy| = 40 > |dx| = 30 — вертикаль, фиксация.
  assert.equal(core2.move(X0 + 30, Y0 - 40).action, 'locked');
  assert.equal(core2.state, 'locked');
});

test('отмена не ломает повторное удержание (два цикла подряд)', () => {
  const core = createGestureCore();

  // Первый цикл: удержание → отмена свайпом влево.
  core.down(X0, Y0);
  core.timerFire();
  assert.equal(core.move(X0 - 40, Y0).action, 'cancel');
  assert.equal(core.state, 'idle');

  // Второй цикл: снова фиксация и повторное нажатие — остановка.
  core.down(X0 + 40, Y0);
  assert.equal(core.state, 'holding');
  assert.equal(core.timerFire().action, 'recording');
  assert.equal(core.move(X0 + 40, Y0 - 40).action, 'locked');
  assert.equal(core.state, 'locked');
  assert.equal(core.down(X0, Y0).action, 'stopLocked');
  assert.equal(core.state, 'idle');
});

test('движение до фиксации (до таймера) не ломает сценарий', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  assert.equal(core.state, 'holding');

  // Палец норовит свайпнуть, пока таймер не истёк.
  assert.equal(core.move(X0 - 60, Y0 - 60).action, 'ignore');
  assert.equal(core.state, 'holding');

  // И таймер срабатывает как обычно.
  assert.equal(core.timerFire().action, 'recording');
  assert.equal(core.state, 'recording');
});

test('фиксация: подъём пальца на locked НЕ останавливает запись', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  core.timerFire();
  core.move(X0, Y0 - 40);
  assert.equal(core.state, 'locked');

  const up = core.up();
  assert.equal(up.action, 'ignore');
  assert.equal(core.state, 'locked');
});

test('фиксация: повторное нажатие останавливает запись', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  core.timerFire();
  core.move(X0, Y0 - 40);
  assert.equal(core.state, 'locked');

  const stop = core.down(X0, Y0 - 60);
  assert.equal(stop.action, 'stopLocked');
});

test('подъём пальца в recording — stopRecording', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  core.timerFire();
  assert.equal(core.state, 'recording');

  const up = core.up();
  assert.equal(up.action, 'stopRecording');
  assert.equal(core.state, 'idle');
});

test('pointercancel возвращает исходное состояние', () => {
  const core = createGestureCore();
  core.down(X0, Y0);

  const canceledHolding = core.cancel();
  assert.equal(canceledHolding.action, 'cancel');
  assert.equal(canceledHolding.from, 'holding');
  assert.equal(core.state, 'idle');

  core.down(X0, Y0);
  core.timerFire();
  const canceledRecording = core.cancel();
  assert.equal(canceledRecording.from, 'recording');
  assert.equal(core.state, 'idle');
});

test('move вне записи игнорируется', () => {
  const core = createGestureCore();
  assert.equal(core.move(X0, Y0 - 40).action, 'ignore');

  core.down(X0, Y0);
  assert.equal(core.move(X0, Y0 - 40).action, 'ignore');
  assert.equal(core.state, 'holding');
});

test('регресс R6-R2: после stopLocked кнопка жива — следующий down стартует таймер', () => {
  const core = createGestureCore();
  core.down(X0, Y0);
  core.timerFire();
  assert.equal(core.move(X0, Y0 - 40).action, 'locked');
  assert.equal(core.state, 'locked');

  // Повторное нажатие — стоп зафиксированной записи.
  assert.equal(core.down(X0, Y0 - 100).action, 'stopLocked');
  assert.equal(core.state, 'idle');

  // Кнопка жива: следующий down стартует таймер, up даёт тап.
  const again = core.down(X0, Y0 + 20);
  assert.equal(again.action, 'startTimer');
  assert.equal(core.state, 'holding');
  assert.equal(core.up().action, 'tap');
  assert.equal(core.state, 'idle');

  // Второй прогон удержания: таймер срабатывает, запись начинается.
  core.down(X0, Y0);
  assert.equal(core.timerFire().action, 'recording');
  assert.equal(core.state, 'recording');
  // И свайп вверх снова фиксирует запись.
  assert.equal(core.move(X0, Y0 - 40).action, 'locked');
  assert.equal(core.state, 'locked');
  // И остановка зафиксированной записи через повторное нажатие.
  assert.equal(core.down(X0, Y0).action, 'stopLocked');
  assert.equal(core.state, 'idle');
});

// ── DOM-уровень: кнопка + заглушки рекордера ──────────────────────────────────

/** Минимальная заглушка DOM, которая не требует jsdom (новая зависимость не добавляется). */
function fakeClassList() {
  const set = new Set();
  return {
    add: (c) => set.add(c),
    remove: (c) => set.delete(c),
    has: (c) => set.has(c),
  };
}

function fakeButton() {
  const listeners = {};
  const btn = {
    classList: fakeClassList(),
    style: {},
    textContent: '',
    setPointerCapture() {},
    addEventListener(t, h) {
      (listeners[t] ??= []).push(h);
    },
    removeEventListener(t, h) {
      listeners[t] = (listeners[t] ?? []).filter((x) => x !== h);
    },
    replaceChildren(...nodes) {
      btn._children = nodes;
      btn.textContent = '';
    },
    _children: [],
    _listeners: listeners,
    _ariaLabel: 'Создать задачу',
    setAttribute(name, value) {
      if (name === 'aria-label' || name === 'title') {
        btn._ariaLabel = value;
      }
    },
    getAttribute(name) {
      if (name === 'aria-label' || name === 'title') {
        return btn._ariaLabel;
      }
      return null;
    },
  };
  return btn;
}

function emit(btn, type, event = {}) {
  const evt = { preventDefault() {}, pointerId: 1, ...event };
  for (const h of btn._listeners[type] ?? []) {
    h(evt);
  }
}

function flush() {
  return new Promise((resolve) => setImmediate(resolve));
}

function installFakeMedia() {
  const origNav = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  const origMR = Object.getOwnPropertyDescriptor(globalThis, 'MediaRecorder');
  const origRAF = Object.getOwnPropertyDescriptor(globalThis, 'requestAnimationFrame');
  const state = { getUserMediaCalls: 0 };
  Object.defineProperty(globalThis, 'navigator', {
    value: {
      mediaDevices: {
        getUserMedia: async () => {
          state.getUserMediaCalls++;
          return { getTracks: () => [{ stop() {} }] };
        },
      },
      vibrate() {},
    },
    configurable: true,
    writable: true,
  });
  class FakeRecorder {
    constructor() {
      this.state = 'inactive';
      this.mimeType = 'audio/webm';
      this._listeners = {};
    }
    addEventListener(type, handler) {
      (this._listeners[type] ??= []).push(handler);
    }
    start() {
      this.state = 'recording';
    }
    stop() {
      this.state = 'inactive';
      const listeners = this._listeners.stop ?? [];
      this._listeners.stop = [];
      for (const h of listeners) {
        h();
      }
    }
  }
  globalThis.MediaRecorder = FakeRecorder;
  globalThis.requestAnimationFrame = undefined;
  return {
    state,
    restore() {
      if (origNav) {
        Object.defineProperty(globalThis, 'navigator', origNav);
      } else {
        delete globalThis.navigator;
      }
      if (origMR) {
        Object.defineProperty(globalThis, 'MediaRecorder', origMR);
      } else {
        delete globalThis.MediaRecorder;
      }
      if (origRAF) {
        Object.defineProperty(globalThis, 'requestAnimationFrame', origRAF);
      } else {
        delete globalThis.requestAnimationFrame;
      }
    },
  };
}

test('свайп влево: запись отменена — ничего не отправлено, иконка «+»', async () => {
  const fake = installFakeMedia();
  try {
    const btn = fakeButton();
    const sent = [];
    const unsupported = [];
    const detach = attachAddGesture(btn, {
      onText: () => assert.fail('тап не должен открыть экран создания во время записи'),
      onVoiceRecorded: (r) => sent.push(r),
      onUnsupported: () => unsupported.push(true),
    });

    mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
    try {
      emit(btn, 'pointerdown', { clientX: X0, clientY: Y0 });
      mock.timers.tick(HOLD_MS);
      await flush();

      assert.equal(fake.state.getUserMediaCalls, 1, 'микрофон должен открыться');
      assertSvgIcon(btn, ICON_MIC);
      assert.equal(btn._ariaLabel, 'Остановить');

      // Свайп влево 40 px — отмена.
      emit(btn, 'pointermove', { clientX: X0 - 40, clientY: Y0 });
      await flush();

      assertSvgIcon(btn, ICON_PLUS);
      assert.deepEqual(sent, [], 'файл НЕ отправляется');
      assert.deepEqual(unsupported, []);

      // Подъём пальца после отмены — ничего не отправляет.
      emit(btn, 'pointerup', { clientX: X0 - 40, clientY: Y0 });
      await flush();
      assert.deepEqual(sent, [], 'после отмены и подъёма ничего не отправляется');
    } finally {
      mock.timers.reset();
    }
    detach.destroy();
  } finally {
    fake.restore();
  }
});

test('onStateChange: тап с удержанием → recording → locked → idle (cancel)', async () => {
  const fake = installFakeMedia();
  try {
    const btn = fakeButton();
    const states = [];
    const detach = attachAddGesture(btn, {
      onVoiceRecorded: () => {},
      onStateChange: (s) => states.push(s),
      isSupported: () => true,
    });

    mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
    try {
      emit(btn, 'pointerdown', { clientX: X0, clientY: Y0 });
      mock.timers.tick(HOLD_MS);
      await flush();
      assert.deepEqual(states, ['recording']);

      emit(btn, 'pointermove', { clientX: X0, clientY: Y0 - 40 });
      await flush();
      assert.deepEqual(states, ['recording', 'locked']);

      // cancel() — публичный API для кнопки «Отмена» в доке.
      detach.cancel();
      assert.deepEqual(states, ['recording', 'locked', 'idle']);
      assert.equal(detach.state, 'idle');
    } finally {
      mock.timers.reset();
    }
    detach.destroy();
  } finally {
    fake.restore();
  }
});

test('cancel() отменяет запись БЕЗ жеста (без движения пальца) — док возвращается в idle', async () => {
  const fake = installFakeMedia();
  try {
    const btn = fakeButton();
    const states = [];
    const detach = attachAddGesture(btn, {
      onVoiceRecorded: () => {},
      onStateChange: (s) => states.push(s),
      isSupported: () => true,
    });

    mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
    try {
      emit(btn, 'pointerdown', { clientX: X0, clientY: Y0 });
      mock.timers.tick(HOLD_MS);
      await flush();
      assert.deepEqual(states, ['recording']);

      detach.cancel();
      assert.deepEqual(states, ['recording', 'idle']);
      assert.equal(detach.state, 'idle');
    } finally {
      mock.timers.reset();
    }
    detach.destroy();
  } finally {
    fake.restore();
  }
});

test('фиксация свайпом вверх: замок; палец отпускается — запись остаётся; повторное нажатие отправляет файл', async () => {
  const fake = installFakeMedia();
  try {
    const btn = fakeButton();
    const sent = [];
    const detach = attachAddGesture(btn, {
      onText: () => {},
      onVoiceRecorded: (r) => sent.push(r),
    });

    mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
    try {
      emit(btn, 'pointerdown', { clientX: X0, clientY: Y0 });
      mock.timers.tick(HOLD_MS);
      await flush();

      // Свайп вверх 40 px — фиксация.
      emit(btn, 'pointermove', { clientX: X0, clientY: Y0 - 40 });
      await flush();
      assertSvgIcon(btn, ICON_LOCK);

      // Подъём пальца — запись остаётся (ничего не отправляется).
      emit(btn, 'pointerup', { clientX: X0, clientY: Y0 - 40 });
      await flush();
      assert.deepEqual(sent, []);

      // Повторное нажатие → стоп → файл улетает, иконка «+».
      emit(btn, 'pointerdown', { clientX: X0, clientY: Y0 - 60 });
      await flush();
      assert.equal(sent.length, 1, 'зафиксированная запись отправляется при остановке');
      assertSvgIcon(btn, ICON_PLUS);
    } finally {
      mock.timers.reset();
    }
    detach.destroy();
  } finally {
    fake.restore();
  }
});

test('свайп влево во время pending start: рекордер и пульс гасятся, recordingStarted не выставляется', async () => {
  const origNav = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  const origMR = Object.getOwnPropertyDescriptor(globalThis, 'MediaRecorder');
  const origRaf = Object.getOwnPropertyDescriptor(globalThis, 'requestAnimationFrame');
  const origCaf = Object.getOwnPropertyDescriptor(globalThis, 'cancelAnimationFrame');
  const origAC = Object.getOwnPropertyDescriptor(globalThis, 'AudioContext');

  let resolveMedia;
  const getUserMediaPromise = new Promise((resolve) => {
    resolveMedia = resolve;
  });
  const state = { getUserMediaCalls: 0, cancelRafCalls: 0, rafScheduled: 0 };
  Object.defineProperty(globalThis, 'navigator', {
    value: {
      mediaDevices: {
        getUserMedia: async () => {
          state.getUserMediaCalls++;
          return getUserMediaPromise;
        },
      },
      vibrate() {},
    },
    configurable: true,
    writable: true,
  });
  class FakeRecorder {
    constructor() {
      this.state = 'inactive';
      this.mimeType = 'audio/webm';
      this._listeners = {};
    }
    addEventListener(type, handler) {
      (this._listeners[type] ??= []).push(handler);
    }
    start() {
      this.state = 'recording';
    }
    stop() {
      this.state = 'inactive';
      const listeners = this._listeners.stop ?? [];
      this._listeners.stop = [];
      for (const h of listeners) {
        h();
      }
    }
  }
  globalThis.MediaRecorder = FakeRecorder;
  globalThis.requestAnimationFrame = (cb) => {
    state.rafScheduled++;
    return state.rafScheduled;
  };
  globalThis.cancelAnimationFrame = () => {
    state.cancelRafCalls++;
  };
  globalThis.AudioContext = class {
    createMediaStreamSource() {
      return { connect() {} };
    }
    createAnalyser() {
      return {
        fftSize: 256,
        frequencyBinCount: 8,
        getFloatTimeDomainData(d) {
          d.fill(0.5);
        },
      };
    }
    close() {}
  };

  try {
    const btn = fakeButton();
    const sent = [];
    const detach = attachAddGesture(btn, {
      onText: () => {},
      onVoiceRecorded: (r) => sent.push(r),
    });

    mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
    try {
      emit(btn, 'pointerdown', { clientX: X0, clientY: Y0 });
      mock.timers.tick(HOLD_MS);
      await flush();
      assert.equal(state.getUserMediaCalls, 1, 'микрофон запросил доступ');

      // Свайп влево, пока getUserMedia ещё не разрешился.
      emit(btn, 'pointermove', { clientX: X0 - 40, clientY: Y0 });
      await flush();
      assertSvgIcon(btn, ICON_PLUS);

      // Микрофон наконец открылся — пульс создаётся и тут же гасится.
      resolveMedia({ getTracks: () => [{ stop() {} }] });
      await flush();
      await flush();

      assertSvgIcon(btn, ICON_PLUS);
      assert.deepEqual(sent, [], 'файл не отправляется');
      assert.equal(state.cancelRafCalls, 1, 'RAF-пульса должен быть отменён');
    } finally {
      mock.timers.reset();
    }
    detach.destroy();
  } finally {
    if (origNav) {
      Object.defineProperty(globalThis, 'navigator', origNav);
    } else {
      delete globalThis.navigator;
    }
    if (origMR) {
      Object.defineProperty(globalThis, 'MediaRecorder', origMR);
    } else {
      delete globalThis.MediaRecorder;
    }
    if (origRaf) {
      Object.defineProperty(globalThis, 'requestAnimationFrame', origRaf);
    } else {
      delete globalThis.requestAnimationFrame;
    }
    if (origCaf) {
      Object.defineProperty(globalThis, 'cancelAnimationFrame', origCaf);
    } else {
      delete globalThis.cancelAnimationFrame;
    }
    if (origAC) {
      Object.defineProperty(globalThis, 'AudioContext', origAC);
    } else {
      delete globalThis.AudioContext;
    }
  }
});

test('0.3.0-11: idle без classes recording/locked и кнопка «+» зелёная (класс sq-add)', () => {
  const btn = fakeButton();
  btn.className = 'sq-btn sq-add';
  const detach = attachAddGesture(btn, {});

  assert.equal(btn.classList.has('recording'), false, 'idle не должен иметь recording');
  assert.equal(btn.classList.has('locked'), false, 'idle не должен иметь locked');
  assert.ok(btn.className.includes('sq-add'), 'idle — базовый класс кнопки «+» (зелёный стиль через .sq-btn.sq-add)');

  detach.destroy();
});

test('0.3.0-11: recording добавляет класс recording, locked — класс locked без recording', async () => {
  const fake = installFakeMedia();
  try {
    const btn = fakeButton();
    btn.className = 'sq-btn sq-add';
    const detach = attachAddGesture(btn, {});

    mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
    try {
      emit(btn, 'pointerdown', { clientX: X0, clientY: Y0 });
      mock.timers.tick(HOLD_MS);
      await flush();

      assert.equal(btn.classList.has('recording'), true, ' recording должен стоять во время записи');
      assert.equal(btn.classList.has('locked'), false, 'locked ещё нет');

      // Свайп вверх — фиксация: recording снимается, locked добавляется.
      emit(btn, 'pointermove', { clientX: X0, clientY: Y0 - 40 });
      await flush();

      assert.equal(btn.classList.has('recording'), false, 'recording снимается при фиксации');
      assert.equal(btn.classList.has('locked'), true, 'locked должен стоять при фиксации');
    } finally {
      mock.timers.reset();
    }
    detach.destroy();
  } finally {
    fake.restore();
  }
});

test('0.3.0-11: отмена (свайп влево) и сброс снимают recording/locked', async () => {
  const fake = installFakeMedia();
  try {
    const btn = fakeButton();
    btn.className = 'sq-btn sq-add';
    const detach = attachAddGesture(btn, {});

    mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
    try {
      emit(btn, 'pointerdown', { clientX: X0, clientY: Y0 });
      mock.timers.tick(HOLD_MS);
      await flush();
      assert.equal(btn.classList.has('recording'), true);

      // Свайп влево — отмена.
      emit(btn, 'pointermove', { clientX: X0 - 40, clientY: Y0 });
      await flush();

      assert.equal(btn.classList.has('recording'), false, 'отмена снимает recording');
      assert.equal(btn.classList.has('locked'), false, 'отмена не оставляет locked');
      assertSvgIcon(btn, ICON_PLUS);
    } finally {
      mock.timers.reset();
    }
    detach.destroy();
  } finally {
    fake.restore();
  }
});

test('0.3.0-11: остановка записи (pointerup в recording) снимает recording', async () => {
  const fake = installFakeMedia();
  try {
    const btn = fakeButton();
    btn.className = 'sq-btn sq-add';
    const sent = [];
    const detach = attachAddGesture(btn, { onVoiceRecorded: (r) => sent.push(r) });

    mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
    try {
      emit(btn, 'pointerdown', { clientX: X0, clientY: Y0 });
      mock.timers.tick(HOLD_MS);
      await flush();
      assert.equal(btn.classList.has('recording'), true);

      emit(btn, 'pointerup', { clientX: X0, clientY: Y0 });
      await flush();

      assert.equal(btn.classList.has('recording'), false, 'запись остановлена — recording снимается');
      assert.equal(btn.classList.has('locked'), false, 'locked не должен остаться');
      assertSvgIcon(btn, ICON_PLUS);
    } finally {
      mock.timers.reset();
    }
    detach.destroy();
  } finally {
    fake.restore();
  }
});
