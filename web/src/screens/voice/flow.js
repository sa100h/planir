// Поток экрана «Голос» (вынесен из конструктора — карта t_5c4354b1).
//
// Все шаги — функции верхнего уровня, каждая получает контекст `ctx` и делает
// одно дело: запись, отправка, опрос, подтверждение. Состояние и рисование
// приходят снаружи, поэтому шаги проверяются без DOM и без микрофона.
//
// Зачем так: измеритель CRAP сворачивает вложенные замыкания в объявленный
// конструктор, поэтому «тонкий конструктор» получается только тогда, когда
// шаги объявлены на уровне модуля, а не внутри него.

import { createRecorder, microphoneErrorText } from './recorder.js';
import {
  editAttemptsLeft,
  extensionFor,
  MIN_STAGE_MS,
  nextStage,
  POLL_ATTEMPTS,
  pollOutcome,
  stageForPayload,
  stageHoldMs,
  voiceErrors,
} from './logic.js';

/**
 * @typedef {object} VoiceContext
 * @property {object} client клиент API (`post`/`get`/`upload`).
 * @property {object} state состояние экрана (см. `logic.js::initialState`).
 * @property {() => void} render перерисовать экран.
 * @property {(ms: number) => Promise<void>} pause пауза между опросами.
 * @property {() => object|null} getRecorder текущий рекордер.
 * @property {(recorder: object|null) => void} setRecorder запомнить рекордер.
 * @property {() => boolean} isCancelled отменён ли текущий проход.
 * @property {(value: boolean) => void} setCancelled отметить отмену.
 * @property {(error: object) => void} failWith показать отказ.
 * @property {() => number} now отметки времени этапов (испытания — фейк).
 * @property {number|null} stageSince когда начался текущий этап.
 * @property {object|null} lastResult записанная запись для повторной отправки.
 */

// ── запись ───────────────────────────────────────────────────────────────

/** Начать запись: создать рекордер и перейти в фазу `recording`. */
export async function startRecording(ctx) {
  const { state, render } = ctx;
  state.error = null;
  state.hint = null;
  ctx.setCancelled(false);
  ctx.stageSince = ctx.now();
  ctx.clearLastResult?.();
  const recorder = createRecorder({
    onTick: (seconds) => {
      state.seconds = seconds;
      render();
    },
    onAutoStop: (result) => {
      // Предел 15 минут: сервер такую запись отвергнет (422), поэтому
      // отправляем то, что успели, — это честнее, чем потерять диктовку.
      uploadRecord(ctx, result);
    },
  });
  ctx.setRecorder(recorder);
  try {
    await recorder.start();
    state.phase = 'recording';
    state.seconds = 0;
  } catch (error) {
    ctx.setRecorder(null);
    state.error = voiceErrors.microphone({ name: error?.name, text: microphoneErrorText(error) });
    state.phase = 'idle';
  }
  render();
}

/** Остановить запись и отправить её на разбор. */
export async function stopRecording(ctx) {
  const recorder = ctx.getRecorder();
  if (!recorder) {
    return;
  }
  const result = await recorder.stop();
  ctx.setRecorder(null);
  await uploadRecord(ctx, result);
}

/** Отменить запись, ничего не отправляя. */
export function cancelRecording(ctx) {
  const { state, render } = ctx;
  ctx.getRecorder()?.cancel();
  ctx.setRecorder(null);
  ctx.clearLastResult?.();
  state.seconds = 0;
  state.phase = 'idle';
  state.hint = 'Запись отменена.';
  render();
}

// ── загрузка и разбор ────────────────────────────────────────────────────

/** Минимальная длительность этапа (см. `logic.js::stageHoldMs`). */
async function holdStage(ctx, minMs = MIN_STAGE_MS) {
  const since = ctx.stageSince ?? ctx.now();
  const wait = stageHoldMs(ctx.now(), since, minMs);
  if (wait > 0) {
    await ctx.pause(wait);
  }
}

/**
 * Переключиться на этап: удержать текущий ≥ hold мс, затем перерисовать.
 * Этап помечается как «видимый» только если сейчас он реально показан —
 * у держания есть смысл с момента появления в экране, не раньше.
 */
async function setStage(ctx, stage, { hold = MIN_STAGE_MS } = {}) {
  const uiPhase = stage === 'done' ? 'confirm' : stage;
  if (hold > 0) {
    await holdStage(ctx, hold);
  }
  ctx.stageSince = ctx.now();
  ctx.state.phase = uiPhase;
  if (stage === 'uploading') {
    ctx.state.processingStartedAt = ctx.now();
    ctx.state.elapsedSec = 0;
  }
  ctx.render();
}

/** Применить событие к машине: сменить UI-фазу или показать отказ. */
async function transition(ctx, event, { hold = MIN_STAGE_MS } = {}) {
  const current = ctx.state.phase;
  const target = nextStage(current, event);
  if (target === null) {
    return false;
  }
  const holdable = ['recording', 'uploading', 'recognizing', 'parsing'].includes(current);
  await setStage(ctx, target, { hold: holdable ? hold : 0 });
  return true;
}

/** Отправить запись и запустить опрос разбора. */
export async function uploadRecord(ctx, result) {
  const { client, state } = ctx;
  if (ctx.isCancelled()) {
    return;
  }
  // Запись остаётся в памяти, чтобы «Повторить» мог отправить её снова.
  ctx.setLastResult?.(result);
  state.size = result.blob.size;
  state.seconds = 0;
  state.elapsedSec = 0;
  // recording/idle → uploading; failed → uploading (повтор).
  if (state.phase === 'recording' || state.phase === 'idle') {
    await transition(ctx, 'send');
  } else if (state.phase === 'failed') {
    await transition(ctx, 'retry');
  }

  const name = `voice.${extensionFor(result.mimeType)}`;
  const form = new FormData();
  form.append('file', result.blob, name);
  form.append('duration', String(Math.max(1, Math.round(result.seconds))));
  form.append('mimeType', result.mimeType);
  form.append('fileName', name);
  // Источник загрузки: голос, записанный в Mini App, не дублируется
  // превью-подтверждением в Telegram (карта t_0b96246f, 0.7.18).
  form.append('source', 'miniapp');

  let job;
  try {
    job = await client.upload('/voice', form);
  } catch (error) {
    ctx.failWith(error);
    return;
  }

  state.jobId = job?.id ?? null;
  // Переход uploading → recognizing через машину состояний.
  await transition(ctx, 'upload-ok');
  if (ctx.isCancelled()) {
    return;
  }
  await pollJob(ctx, state.jobId);
}

/** Опрашивать разбор, пока он не закончится или не выйдет время. */
export async function pollJob(ctx, jobId) {
  const { client, pause, state } = ctx;
  if (!jobId) {
    ctx.failWith(voiceErrors.noJob());
    return;
  }
  let unknownStreak = 0;
  for (let attempt = 0; attempt < POLL_ATTEMPTS; attempt += 1) {
    if (ctx.isCancelled()) {
      return;
    }
    await pause(ctx.pollIntervalMs);
    let payload;
    try {
      payload = await client.get(`/voice/jobs/${jobId}`);
    } catch (error) {
      ctx.failWith(error);
      return;
    }
    const outcome = pollOutcome({
      status: payload?.status ?? 'unknown',
      pendingId: payload?.pendingId ?? null,
      error: payload?.error ?? null,
      unknownStreak,
    });
    if (outcome.kind === 'failed') {
      ctx.failWith(outcome.error);
      return;
    }
    if (outcome.kind === 'confirm') {
      state.jobStatus = payload.status;
      state.pendingId = payload.pendingId;
      state.fields = payload.fields ?? {};
      state.editText = String(payload.fields?.transcript ?? '');
      state.attemptsLeft = null;
      // Пока подтверждение не появилось, этап «разбираю задачу» держится ≥ MIN_STAGE_MS.
      if (state.phase === 'recognizing') {
        await transition(ctx, 'transcript');
      }
      await transition(ctx, 'done');
      // Подтверждение показано — повторной отправки больше нет, память освобождаем.
      ctx.clearLastResult?.();
      return;
    }
    state.jobStatus = payload?.status ?? 'unknown';
    const transcript = payload?.fields?.transcript ?? null;
    const target = stageForPayload({ status: state.jobStatus, transcript });
    if (target === 'parsing' && state.phase !== 'parsing') {
      await transition(ctx, 'transcript');
    } else if (state.phase !== 'recognizing' && state.phase !== 'parsing') {
      await transition(ctx, 'upload-ok');
    }
    unknownStreak = outcome.streak ?? 0;
  }
  ctx.failWith(voiceErrors.timeout());
}

// ── подтверждение ────────────────────────────────────────────────────────

/** Подтвердить распознанную задачу. */
export async function confirmTask(ctx) {
  const { client, state, render } = ctx;
  if (state.busy || !state.pendingId) {
    return;
  }
  state.busy = true;
  state.error = null;
  render();
  try {
    const result = await client.post(`/confirmations/${state.pendingId}/confirm`);
    ctx.clearLastResult?.();
    state.created = {
      taskId: result?.taskId,
      title: state.fields?.title,
      calendarSync: result?.calendarSync,
    };
    state.phase = 'created';
  } catch (error) {
    state.error = error;
  }
  state.busy = false;
  render();
}

/** Пересчитать поля по исправленной формулировке. */
export async function editFields(ctx) {
  const { client, state, render } = ctx;
  const text = state.editText.trim();
  if (state.busy || !state.pendingId || !text) {
    return;
  }
  state.busy = true;
  state.error = null;
  render();
  try {
    const result = await client.post(`/confirmations/${state.pendingId}/fields`, { text });
    state.fields = result?.fields ?? state.fields;
    state.attemptsLeft = editAttemptsLeft(result, state.attemptsLeft);
    state.editText = String(result?.fields?.transcript ?? text);
  } catch (error) {
    if (error.status === 409) {
      state.attemptsLeft = 0;
      state.error = voiceErrors.editLimit();
    } else {
      state.error = error;
    }
  }
  state.busy = false;
  render();
}

/** Отказаться от подтверждения (на сервере отмены нет — истечёт по TTL). */
export function cancelConfirm(ctx) {
  const { state, render } = ctx;
  state.phase = 'idle';
  state.hint = 'Задача не создана. Подтверждение истечёт само через 30 минут.';
  state.pendingId = null;
  state.fields = null;
  render();
}
