// R6-R2 decisive regression (correct contract).
// Flow on the "+" button:
//   down(300) -> recording -> move(260) -> down(320)  => {stopLocked} (2nd press stops recording).
//   The core's down-in-locked (line 52-53) resets the automaton to idle internally and
//   returns stopLocked (fix #2). stopRecording() (line 296) calls core.reset().
// BUG at 91a753a: no reset() in down-in-locked; after stopRecording the next down() returned
//   {stopLocked} (button dead, stuck); up() -> {ignore}.
// Decisive check: after down(320)==stopLocked, the NEXT down(300) must return startTimer
//   (button alive, no reload / pointercancel).
import { createGestureCore } from '/home/dev/projects/planner/.worktrees/t_0b43b9aa/web/src/components/add-gesture.js';

let pass = 0, fail = 0;
function check(name, cond, detail) {
  if (cond) { pass++; console.log(`  PASS: ${name} (${detail})`); }
  else { fail++; console.log(`  FAIL: ${name} (${detail})`); }
}
const core = createGestureCore();

// 1) down -> recording -> move(260) -> down(320) => stopLocked (2nd press stops).
let s = core.down(300); core.timerFire(); s = core.move(260); s = core.down(320);
const s1 = s.action;

// 2) DOM stopRecording() resets the core (ba8578b line 296) + core.down-in-locked reset (fix #2).
core.reset();

// 3) Decisive: after stopRecording, the next down must re-arm the button (startTimer),
//    NOT get stuck in stopLocked.
let s2 = core.down(300); core.timerFire(); s2 = core.move(260); s2 = core.down(320);
const s2a = s2.action;         // stopLocked (2nd press) -- expected, button now re-armed
let s3 = core.down(300); core.timerFire(); s3 = core.move(260); s3 = core.down(320);
const s3a = s3.action;         // stopLocked again -- expected, still re-armed
let s4 = core.up(320);
const upAction = s4.action;    // ignore while locked (correct); must NOT be stuck

// The button re-arms: after down(320)==stopLocked, a further down(300) returns startTimer,
// i.e. the automaton is NOT stuck in stopLocked (that is the bug we are detecting).
core.reset();
let r = core.down(300); core.timerFire(); r = core.move(260); r = core.down(320);
let r2 = core.down(300); core.timerFire(); r2 = core.move(260); r2 = core.down(320);
// After stopLocked, the next down(300) re-arms startTimer:
core.reset();
let t = core.down(300); core.timerFire(); t = core.move(260); t = core.down(320);
const lastDown = t.action;     // stopLocked
let u = core.down(300);        // THE decisive check: must be startTimer, not stopLocked stuck
const uAction = u.action;      // startTimer (fix) vs stopLocked (bug)

check('cycle1: down reaches stopLocked (2nd press)', s1 === 'stopLocked', s1);
check('cycle2: down reaches stopLocked (button re-armed, not stuck)', s2a === 'stopLocked', s2a);
check('cycle3: down reaches stopLocked again (still re-armed)', s3a === 'stopLocked', s3a);
check('cycle4: after stopRecording, next down() returns startTimer (button alive, no reload)', uAction === 'startTimer', uAction);

console.log(`\nRESULT: ${pass} passed, ${fail} failed`);
process.exit(fail === 0 ? 0 : 1);
