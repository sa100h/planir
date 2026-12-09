import { groupMatrix, MATRIX_QUADRANTS } from '/home/dev/projects/planner/.worktrees/t_0948c36c/web/src/screens/backlog/logic.js';
import { matrixView } from '/home/dev/projects/planner/.worktrees/t_0948c36c/web/src/screens/backlog/matrix-view.js';

let pass = 0, fail = 0;
function check(name, cond, extra='') { if (cond) { pass++; console.log('  ✔ ' + name); } else { fail++; console.log('  ✘ ' + name + (extra ? ' — ' + extra : '')); } }

function fakeEl(tag, opts = {}) {
  const _class = { v: opts.className ?? '' };
  const _text = { v: opts.text ?? '' };
  const node = { _attrs: opts.attrs ?? {}, _events: opts.on ?? {}, _children: [],
    className: undefined, textContent: undefined, firstChild: null };
  Object.defineProperty(node, 'className', { get: () => _class.v, set: (v) => { _class.v = v; } });
  Object.defineProperty(node, 'textContent', { get: () => _text.v, set: (v) => { _text.v = String(v); } });
  Object.defineProperty(node, 'firstChild', { get: () => node._children[0] ?? null });
  Object.defineProperty(node, '__tag', { get: () => () => tag });
  Object.defineProperty(node, '__class', { get: () => () => _class.v });
  Object.defineProperty(node, '__text', { get: () => () => _text.v });
  Object.defineProperty(node, '__data', { get: () => (k) => node._attrs[k] });
  node.append = (...cs) => { node._children.push(...cs.filter(Boolean)); };
  node.setAttribute = (n, v) => { node._attrs[n] = String(v); };
  node.addEventListener = (t, h) => { node._events[t] = h; };
  node.getByClass = (cls) => node._children.filter(c => c.__class() === cls || c.__class().startsWith(cls));
  return node;
}
globalThis.document = { createElement: (t, opts) => fakeEl(t, opts) };

const now = new Date('2026-12-09T14:00:00Z');
const tasks = [
  { id: 'a', title: 'Срочно важно',   priority: 0, dueAt: '2026-12-09T14:00:00Z', status: 'todo' },
  { id: 'b', title: 'Важно не срочн.', priority: 1, dueAt: '2026-12-10T11:00:00Z', status: 'todo' },
  { id: 'c', title: '⏳ Позже',        priority: 2, status: 'todo' },
  { id: 'd', title: 'Готово',          priority: 3, status: 'done' },
  { id: 'e', title: 'Приоритет 9',     priority: 9, status: 'todo' },
  { id: 'f', title: '<script>x</script>', priority: 0, status: 'todo' },
];

const g = groupMatrix(tasks);
check('groupMatrix: приоритет 9 → other (в матрице не виден)', g.other.length === 1 && g.other[0].id === 'e');
check('groupMatrix: квадранты 0,1,2,3 не содержат e', [g['0'],g['1'],g['2'],g['3']].every(q => !q.some(t => t.id==='e')));
check('MATRIX_QUADRANTS порядок ID = 0,1,2,3', JSON.stringify(MATRIX_QUADRANTS.map(q=>q.id)) === JSON.stringify(['0','1','2','3']));

function sections(root) { return [...root._children].filter(n => n.__tag() === 'section'); }
function q0(root) { return sections(root).find(s => s.__data('data-quad') === '0'); }

const root = matrixView({ tasks, filters: { filter: 'all', q: '' } }, { onOpen: () => {}, now });
check('matrixView: ровно 4 квадранта', sections(root).length === 4);
{
  const q = q0(root);
  const cnt = [...q._children].find(c => c.__class() === 'quad-h').getByClass('quad-cnt')[0];
  check('quad 0 счётчик задач = 2 (a + f)', cnt && cnt.textContent === '2', cnt ? `count="${cnt.textContent}"` : 'no cnt');
}

{
  const qlist = [...q0(root)._children].find(c => c.__class() === 'q-list');
  const items = qlist.getByClass('q-item');
  const fx = items.find(i => i.getByClass('q-title')[0] && i.getByClass('q-title')[0].textContent === '<script>x</script>');
  check('x-задача рендерится как текст (q-title.textContent), не как HTML', !!fx);
}

let clickTarget = null;
const root2 = matrixView({ tasks, filters: { filter: 'all', q: '' } }, { onOpen: (t) => { clickTarget = t.id; }, now });
{
  const items = [...q0(root2)._children].find(c => c.__class() === 'q-list').getByClass('q-item');
  for (const i of items) { if (i._events.click) i._events.click(); }
  check('тап по задаче → onOpen(f)', clickTarget === 'f', `clickTarget=${clickTarget}`);
}

{
  const q2 = sections(root).find(s => s.__data('data-quad') === '2');
  const ql = [...q2._children].find(c => c.__class() === 'q-list');
  const items = ql.getByClass('q-item');
  const cdue = items.flatMap(i => i.getByClass('q-due'));
  check('задача без срока показывает «без срока»', cdue.some(s => s.textContent === 'без срока'));
}

{
  const filtered = matrixView({ tasks, filters: { filter: '1', q: '' } }, { onOpen: () => {}, now });
  const fq0 = q0(filtered);
  const flist = [...fq0._children].find(c => c.__class() === 'q-list');
  const empties = flist.getByClass('q-empty');
  check('фильтр по priority скрывает задачи из квадранта (→ Пусто)', empties.length === 1 && empties[0].textContent === 'Пусто');
}

console.log(`\n=== ${pass} passed, ${fail} failed ===`);
if (fail > 0) process.exit(1);
