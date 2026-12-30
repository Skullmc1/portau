const $ = (id) => document.getElementById(id);
const NAMES = ['A', '2', '3', '4', '5', '6', '7', '8', '9', '10', 'J', 'Q', 'K', 'Joker'];
const FULL = ['Ace', '2', '3', '4', '5', '6', '7', '8', '9', '10', 'Jack', 'Queen', 'King', 'Joker'];
const KEYS = { a: 0, 1: 0, 2: 1, 3: 2, 4: 3, 5: 4, 6: 5, 7: 6, 8: 7, 9: 8, 0: 9, j: 10, q: 11, k: 12, w: 13 };
const JOKER = 13, GAP = 255;
let view, advice, picked = null, peek = null, before = null;

const tell = window.ipc
  ? (m) => window.ipc.postMessage(JSON.stringify(m))
  : (m) => fetch('/say', { method: 'POST', body: JSON.stringify(m) });
async function listen() {
  window.heard = null;
  for (;;) {
    try { const first = heard == null; (0, eval)(await (await fetch('/hear' + (first ? '' : '?from=' + heard))).text()); if (first) tell({ do: 'hello' }); }
    catch (e) { console.error(e); window.heard = null; await new Promise((r) => setTimeout(r, 1000)); }
  }
}

const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };

/** A card face: its rank, and a ruler of 13 marks with its own place raised. */
function face(card, tag = 'div') {
  const e = el(tag, 'card' + (card === JOKER ? ' joker' : ''));
  e.append(el('i', '', NAMES[card]));
  let marks = '';
  for (let i = 0; i < 13; i++) {
    const on = card === JOKER || i === card;
    marks += `<path d="M${2 + i * 4} ${on ? 1 : 6}V13" stroke="currentColor" stroke-width="${on ? 2.6 : 1.1}" stroke-linecap="round"/>`;
  }
  e.insertAdjacentHTML('beforeend', `<svg viewBox="0 0 52 14">${marks}</svg>`);
  if (tag === 'button') e.setAttribute('aria-label', FULL[card]);
  return e;
}

const settings = () => ({ rival: $('rival').value, draws: $('draws').value, rules: $('rules').value });
const act = (action) => { picked = peek = null; tell({ do: 'act', id: view.id, action }); };
const top1 = () => ($('hints').checked && advice?.id === view.id ? advice.moves[0]?.action : null);
const same = (a, b) => a && b && a.kind === b.kind && a.card === b.card && a.slot === b.slot;

function words(a) {
  const c = FULL[a.card];
  if (a.kind === 'place') return a.card === JOKER ? `Joker on ${FULL[a.slot]}, +${a.points}` : `Play ${c}, +${a.points}`;
  if (a.kind === 'steal') return `Steal the Joker with ${c}${a.points ? ', +1' : ''}`;
  if (a.kind === 'trade') return `Trade ${c}, −1`;
  return a.kind === 'discard' ? 'Discard hand' : 'Pass';
}

function show(v) {
  before = view; view = v; advice = null; picked = peek = null;
  render();
}

function advise(a) {
  if (!view || a.id !== view.id) return;
  advice = a;
  render();
}

function render() {
  if (!view) return;
  const mover = view.turn, best = top1(), shown = peek ?? best, mine = view.actions.length > 0;
  for (const p of [0, 1]) {
    $('score' + p).textContent = view.score[p];
    $('trades' + p).textContent = `${view.trades[p]} trade${view.trades[p] === 1 ? '' : 's'} left`;
    $('hand' + p).parentElement.classList.toggle('turn', !view.over && mover === p);
    let glow = true;
    $('hand' + p).replaceChildren(...view.hands[p].map((c, i) => {
      if (c === GAP) return el('div', 'card blank');
      const uses = p === mover ? view.actions.filter((a) => a.card === c) : [];
      const b = face(c, 'button');
      b.disabled = !uses.length;
      b.classList.toggle('dead', c !== JOKER && view.board[c] === 1);
      b.classList.toggle('picked', picked === i && p === mover);
      if (glow && best?.card === c && p === mover && best.kind !== 'discard') { b.classList.add('best'); glow = false; }
      if (before && before.id !== view.id && !advice && before.hands[p][i] !== c) b.classList.add('arrive');
      b.onclick = () => { picked = picked === i ? null : i; peek = null; render(); document.querySelectorAll(`#hand${p} .card`)[i]?.focus(); };
      return b;
    }));
  }
  const card = picked == null ? null : view.hands[mover][picked];
  $('board').replaceChildren(...view.board.map((k, r) => {
    const choices = view.actions.filter((a) => a.slot === r);
    // With no card chosen, the real card goes down before a Joker does.
    const a = card == null ? choices.find((x) => x.card !== JOKER) ?? choices[0] : choices.find((x) => x.card === card);
    const b = el('button', 'slot');
    if (k) b.append(face(k === 2 ? JOKER : r)); else b.textContent = NAMES[r];
    b.disabled = !a;
    b.setAttribute('aria-label', a ? words(a) : `${FULL[r]} slot, ${k ? (k === 2 ? 'Joker' : 'filled') : 'empty'}`);
    if (a) {
      b.classList.add('can', 'p' + a.points);
      if (!k) b.append(el('em', '', '+' + a.points));
      b.onclick = () => act(card == null && best?.slot === r ? best : a);
      b.onpointerenter = () => { arcs(r); };
      b.onpointerleave = () => arcs(shown?.slot);
    }
    if (best?.slot === r) b.classList.add('best');
    if (view.last?.slot === r) b.classList.add('last');
    return b;
  }));
  const trade = view.actions.find((a) => a.kind === 'trade' && a.card === card), drop = view.actions.find((a) => a.kind === 'discard' || a.kind === 'pass');
  const bestTrade = best?.kind === 'trade' && card == null ? best : null;
  $('trade').disabled = !(trade ?? bestTrade);
  $('trade').textContent = `Trade ${trade ?? bestTrade ? FULL[(trade ?? bestTrade).card] : 'a card'} for 1 point`;
  $('trade').onclick = () => act(trade ?? bestTrade);
  $('trade').classList.toggle('best', best?.kind === 'trade');
  $('discard').disabled = !drop;
  $('discard').textContent = drop?.kind === 'pass' ? 'Pass' : 'Discard hand';
  $('discard').onclick = () => act(drop);
  $('discard').classList.toggle('best', !!best && same(best, drop));
  $('undo').disabled = !view.undo;
  $('name1').textContent = $('rival').value === 'house' ? 'House' : 'Opponent';

  const l = view.last, who = l && (l.player ? 'They' : 'You');
  const did = !l ? '' : l.kind === 'place' ? `${who} played ${l.card === JOKER ? 'a Joker on ' : ''}${FULL[l.slot]} for ${l.points}.` : l.kind === 'steal' ? `${who} took the Joker from ${FULL[l.slot]}.` : l.kind === 'trade' ? `${who} traded ${FULL[l.card]}.` : l.kind === 'discard' ? `${who} discarded the hand.` : `${who} passed.`;
  const [a, b] = view.score;
  const next = view.over ? (a > b ? `You win ${a} to ${b}.` : a < b ? `You lose ${a} to ${b}.` : `A tie, ${a} each.`) : view.pending ? '' : !mine ? 'They are thinking.' : mover ? 'Enter their move.' : 'Your turn.';
  $('say').textContent = `${did} ${next}`.trim();

  $('picker').hidden = !view.pending;
  if (view.pending) {
    $('pickword').textContent = `Which card did ${mover ? 'they' : 'you'} draw?${view.pending > 1 ? ` ${view.pending} to enter.` : ''} Click it or type it.`;
    kinds(document.querySelector('#picker .kinds'), (c) => view.unseen[c] > 0, (c) => tell({ do: 'draw', id: view.id, card: c }));
  }
  side(best);
  requestAnimationFrame(() => arcs(shown?.slot));
}

function kinds(box, can, pick) {
  box.replaceChildren(...NAMES.map((_, c) => { const b = face(c, 'button'); b.disabled = !can(c); b.onclick = () => pick(c); return b; }));
}

function side(best) {
  $('advice').hidden = !$('hints').checked;
  if (!$('hints').checked) return;
  const m = advice?.id === view.id ? advice.moves : null, pc = (w) => (w > 0.995 && w < 1 ? '99%' : w > 0 && w < 0.005 ? '1%' : Math.round(w * 100) + '%');
  $('chance').textContent = m ? `${words(m[0].action)}. ${view.turn ? 'They win' : 'You win'} ${pc(m[0].win)} of the time.` : view.over ? 'The match is over.' : view.pending ? 'Waiting for the new card.' : view.actions.length ? 'Working it out.' : 'Waiting for their move.';
  $('why').textContent = m ? m[0].why : '';
  $('moves').replaceChildren(...(m ?? []).map((x) => {
    const li = el('li'), b = el('button', '', words(x.action));
    b.append(el('span', '', pc(x.win)));
    b.style.setProperty('--win', x.win * 100 + '%');
    b.title = x.why;
    b.onclick = () => act(x.action);
    b.onpointerenter = () => arcs(x.action.slot);
    b.onpointerleave = () => arcs(best?.slot);
    li.append(b);
    return li;
  }));
}

/** Measures from a slot to the nearest card on each side. Equal arcs are worth 7. */
function arcs(slot) {
  const svg = $('arcs');
  svg.innerHTML = '';
  if (slot == null || view.board[slot]) return;
  const at = [...$('board').children].map((s) => { const r = s.getBoundingClientRect(), o = svg.getBoundingClientRect(); return [r.left - o.left + r.width / 2, r.top - o.top]; });
  let l = slot - 1, r = slot + 1;
  while (l >= 0 && !view.board[l]) l--;
  while (r < 13 && !view.board[r]) r++;
  const both = l >= 0 && r < 13;
  svg.setAttribute('class', !both ? 'p2' : slot - l === r - slot ? 'p7' : 'p4');
  for (const to of [l, r]) {
    if (to < 0 || to > 12) continue;
    const [x0, y] = at[slot], x1 = at[to][0], mid = (x0 + x1) / 2, n = Math.abs(to - slot), h = Math.min(y - 24, 16 + n * 8);
    svg.insertAdjacentHTML('beforeend', `<path d="M${x0} ${y - 5}Q${mid} ${y - 5 - h * 1.5} ${x1} ${y - 5}"/><text x="${mid}" y="${y - 12 - h * 0.75}">${n}</text>`);
  }
}

/* Setting the table */
let sb, sh, spot, gone;
function openSetup(from) {
  sb = from ? [...from.board] : Array(13).fill(0);
  sh = from ? from.hands.map((h) => [0, 1, 2, 3].map((i) => (h[i] == null || h[i] === GAP ? null : h[i]))) : [Array(4).fill(null), Array(4).fill(null)];
  gone = from?.gone ?? [];
  const n = from ?? { score: [0, 0], trades: [4, 4], turn: 0 };
  for (const p of [0, 1]) { $('s' + p).value = n.score[p]; $('t' + p).value = n.trades[p]; }
  $('sturn').value = n.turn;
  spot = nextSpot(1, 0);
  $('wrong').textContent = '';
  drawSetup();
  if (!$('setup').open) $('setup').showModal();
  $('setup').focus();
}
/** The table from the game, to check and correct. The real opponent and the real deck move on from here. */
let seats;
function openLive(from) {
  seats ??= [$('rival').value, $('draws').value];
  $('rival').value = $('draws').value = 'me';
  $('expects').value = 'game';
  tell({ do: 'advice', expects: 'game' });
  openSetup(from);
}
$('setup').addEventListener('close', () => {
  if (seats) [$('rival').value, $('draws').value] = seats;
  seats = null;
});
function nextSpot(p, i) {
  for (const [q, j] of [...Array(8)].map((_, k) => { const n = (p === 1 ? i : 4 + i) + k; return [n % 8 < 4 ? 1 : 0, n % 4]; })) if (sh[q][j] == null) return [q, j];
  return null;
}
function put(c) {
  if (!spot) return;
  const [p, i] = spot;
  sh[p][i] = c;
  spot = nextSpot(p, i);
  drawSetup();
}
function drawSetup() {
  $('wrong').textContent = '';
  $('sboard').replaceChildren(...sb.map((k, r) => {
    const b = el('button', 'slot'); b.dataset.r = r;
    if (k) b.append(face(k === 2 ? JOKER : r)); else b.textContent = NAMES[r];
    b.setAttribute('aria-label', `${FULL[r]} slot, ${['empty', 'its card', 'Joker'][k]}`);
    b.onclick = () => { sb[r] = (k + 1) % 3; drawSetup(); $('sboard').children[r].focus(); };
    return b;
  }));
  document.querySelectorAll('.spots').forEach((box) => {
    const p = +box.dataset.p;
    box.replaceChildren(...sh[p].map((c, i) => {
      const b = c == null ? el('button', 'card blank') : face(c, 'button');
      b.setAttribute('aria-label', `${p ? 'Their' : 'Your'} card ${i + 1}: ${c == null ? 'empty' : FULL[c]}`);
      b.classList.toggle('here', spot?.[0] === p && spot[1] === i);
      b.onclick = () => { spot = [p, i]; drawSetup(); };
      return b;
    }));
  });
  kinds($('skinds'), () => !!spot, put);
}
function closeSetup(set) { if (set) seats = null; $('setup').close(); }
function complain(text) { $('wrong').textContent = text; }

$('new').onclick = () => tell({ do: 'new', ...settings() });
$('undo').onclick = () => tell({ do: 'undo' });
$('edit').onclick = () => openSetup(view);
$('sclear').onclick = () => openSetup(null);
$('scancel').onclick = () => closeSetup();
$('sgo').onclick = () => {
  const n = (id) => ($(id).value === '' ? null : +$(id).value);
  tell({ do: 'setup', ...settings(), table: { board: sb, hands: sh.map((h) => h.filter((c) => c != null)), gone, score: [n('s0'), n('s1')], trades: [n('t0'), n('t1')], turn: +$('sturn').value } });
};
for (const id of ['rival', 'draws', 'rules']) $(id).onchange = () => tell({ do: 'seats', ...settings() });
$('expects').onchange = () => tell({ do: 'advice', expects: $('expects').value });
$('hints').onchange = render;
addEventListener('resize', render);
addEventListener('keydown', (e) => {
  if (e.ctrlKey || e.altKey || e.metaKey || e.target.matches('input, select')) return;
  const c = KEYS[e.key.toLowerCase()];
  if ($('setup').open) {
    if (c != null) { put(c); e.preventDefault(); }
    else if (e.key === 'Backspace') {
      const order = [...sh[1].map((_, i) => [1, i]), ...sh[0].map((_, i) => [0, i])].filter(([p, i]) => sh[p][i] != null), end = order.at(-1);
      if (end) { sh[end[0]][end[1]] = null; spot = end; drawSetup(); }
    }
  } else if (view?.pending && c != null && view.unseen[c]) tell({ do: 'draw', id: view.id, card: c });
  else if (e.key === 'Escape' && picked != null) { picked = null; render(); }
});
if (window.ipc) tell({ do: 'hello' }); else listen();
