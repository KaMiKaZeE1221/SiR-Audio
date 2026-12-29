'use strict';
// Ready-made pages and those that were kept as layouts, and the gallery to pick
// them from. A ready-made page is worked out anew for whatever screen it is on
// and whatever channels, sounds and voices there are, until someone edits it.

/** Small previews show a page as the Basic view would, on the whole screen. */
let posing = false;
function posed(make) {
  const was = [across, cell];
  posing = true;
  [across, cell] = gridFor(innerWidth);
  try { return make(); } finally { posing = false; [across, cell] = was; }
}
/** How much of a page is seen at once, in cells and in pixels. */
function extent() {
  if (posing) return { cols: across, rows: Math.max(3, Math.round((innerHeight - 62) / (cell + 8))), width: innerWidth - 16, height: innerHeight - 70 };
  const width = main.clientWidth - 16;
  // In Advanced mode the row about the Basic view is above the page.
  const height = main.clientHeight - 20 - (simple() ? 0 : width < 560 ? 112 : 62);
  return { cols: across, rows: Math.max(3, Math.round((height + 8) / (cell + 8))), width, height };
}
/** Whether that many columns leave each a good width on this screen. */
const roomy = c => { const w = ((posing ? innerWidth : main.clientWidth) - 8) / c - 8; return c === across || w >= 76 && w <= 140; };
const rowFor = (height, rows) => clamp((height + 8) / rows - 8, 58, 150);
/** Such a page has its own number of columns, and rows that fill the screen. */
function fitGrid(p) {
  if (!p || flat()) return;
  const e = extent();
  cols = p.fill && p.c || across;
  row = p.fill ? rowFor(e.height, p.r || e.rows) : cell;
  const root = document.documentElement.style;
  root.setProperty('--cols', cols);
  root.setProperty('--row', row + 'px');
}

// ---------------------------------------------------------------- Dividing a page

/** Cuts a length into whole parts that are as equal as they can be. */
const split = (all, n) => Array.from({ length: n }, (_, i) => Math.floor((i + 1) * all / n) - Math.floor(i * all / n));

/** Tiles of one kind that share a space. `w` and `h` are the least each needs,
 *  `most` how high one gets, `grow` how much of the spare height it takes and
 *  `like` the shape it should have, width by height. */
const cells = (list, { w = 1, h = 1, most = 12, grow = 1, like = 1.6, share = 1 } = {}) => {
  list = list.filter(Boolean);
  if (!list.length) return null;
  const lines = width => Math.ceil(list.length / Math.max(1, Math.floor(width / w)));
  return {
    share, grow, wide: w,
    least: width => lines(width) * h,
    most: list.length * most,
    lay(x, y, width, height, e, out) {
      let best = null;
      for (let n = lines(width); n <= list.length && n * h <= height; n++) {
        const per = Math.ceil(list.length / n), shape = width / per * (e.width + 8) / e.cols / (height / n * (e.height + 8) / e.rows);
        if (Math.ceil(list.length / per) !== n) continue;
        // Lines of the same length and equal tiles look best.
        const rest = list.length % per, cost = Math.abs(Math.log(shape / like)) + (rest ? .5 - .3 * rest / per + (rest === 1 && per > 2 ? .4 : 0) + (width % rest ? .1 : 0) : 0) + (width % per ? .45 : 0) + (height % n ? .45 : 0);
        if (!best || cost < best.cost - .001) best = { n, per, cost };
      }
      if (!best) { const n = lines(width); best = { n, per: Math.ceil(list.length / n), cost: 1 }; }
      e.cost += best.cost;
      const heights = split(height, best.n);
      let i = 0;
      heights.forEach((_, l) => {
        const count = Math.min(best.per, list.length - i);
        let left = x;
        for (const cw of split(width, count)) { out.push({ x: left, y, spec: { ...list[i++], w: cw, h: heights[l] } }); left += cw; }
        y += heights[l];
      });
    },
  };
};
/** One below the other. */
function stack(kids, { share = 1, grow = 1 } = {}) {
  kids = kids.filter(Boolean);
  if (kids.length < 2) return kids[0] && { ...kids[0], share };
  return {
    share, grow, wide: Math.max(...kids.map(k => k.wide)),
    least: w => kids.reduce((n, k) => n + k.least(w), 0),
    most: kids.reduce((n, k) => n + k.most, 0),
    lay(x, y, w, h, e, out) {
      const has = kids.map(k => k.least(w)), first = [...has];
      for (let rest = h - has.reduce((a, b) => a + b); rest > 0; rest--) {
        // Beside something higher all of it has to be used, whatever it looks like.
        const can = kids.map((k, i) => i).filter(i => kids[i].grow && has[i] < kids[i].most);
        const all = can.length ? can : kids.map((k, i) => i);
        const i = all.reduce((a, b) => (has[b] - first[b] + 1) / (kids[b].grow || .1) < (has[a] - first[a] + 1) / (kids[a].grow || .1) ? b : a);
        has[i]++;
      }
      kids.forEach((k, i) => { k.lay(x, y, w, has[i], e, out); y += has[i]; });
    },
  };
}
/** Side by side, or stacked where that would be too narrow or too long. */
function beside(kids, e) {
  kids = kids.filter(Boolean);
  if (kids.length < 2) return kids[0];
  const sum = kids.reduce((n, k) => n + k.share, 0);
  const widths = kids.map(k => Math.max(k.wide, Math.round(e.cols * k.share / sum)));
  widths[widths.length - 1] = e.cols - widths.slice(0, -1).reduce((a, b) => a + b);
  const least = Math.max(...kids.map((k, i) => k.least(widths[i])));
  if (widths[widths.length - 1] < kids[kids.length - 1].wide || least > e.rows) return stack([...kids].sort((a, b) => a.least(e.cols) - b.least(e.cols)));
  return {
    share: 1, grow: 1, wide: e.cols, least: () => least, most: 99,
    lay(x, y, w, h, e, out) { kids.forEach((k, i) => { k.lay(x, y, widths[i], h, e, out); x += widths[i]; }); },
  };
}
/** Tries every grid that suits the screen and takes the one with the most even
 *  tiles. They come in the order in which the grid gives each its place again. */
function arranged(l, screen, t) {
  let best = null;
  for (let c = 3; c <= BROAD; c++) for (let r = 3; r <= 24; r++) {
    const high = (screen.height + 8) / r - 8;
    if (!roomy(c) || r !== screen.rows && (high < 66 || high > 150)) continue;
    const e = { ...screen, cols: c, rows: r, cost: Math.abs(Math.log(c / screen.cols)) * .5 + Math.abs(Math.log(r / screen.rows)) * .3 }, node = l.make(e, t), out = [];
    if (!node) return null;
    const least = node.least(c), lines = Math.max(least, Math.min(r, node.most));
    node.lay(0, 0, c, lines, e, out);
    // Scrolling is a last resort.
    e.cost += (least > r ? 3 + (least / r - 1) * 2 : 0) + (lines < r ? .3 : 0);
    if (!best || e.cost < best.cost - .001) best = { cost: e.cost, c, r, out };
  }
  return best && { c: best.c, r: best.r, tiles: best.out.sort((a, b) => a.y - b.y || a.x - b.x).slice(0, MOST.tiles).map(o => o.spec) };
}
/** Working one out takes a moment, so the last ones are remembered. */
const worked = new Map();
function readyTiles(l) {
  const e = extent(), t = things(), key = JSON.stringify([l.id, e, state.order, t.chans.map(id => find(id).name), [t.game, t.talk, t.media, t.mix], state.stream, t.boards.map(b => b.id), t.sounds.map(s => s.id), t.voices.map(v => v.id)]);
  if (!worked.has(key)) { if (worked.size > 60) worked.clear(); worked.set(key, arranged(l, e, t)); }
  return worked.get(key);
}

// ---------------------------------------------------------------- What there is

function things() {
  const chans = state.order.filter(id => id[0] === 'c'), called = re => chans.find(id => re.test(find(id).name));
  const side = s => (state.channels.find(c => c.side === s) || {}).id;
  const talk = side(1) || called(/chat|discord|voice|team|call|friend/i) || chans[1] || chans[0];
  const game = side(-1) || called(/game|gaming|play/i) || chans.find(id => id !== talk) || chans[0];
  const media = called(/music|media|spotify|vinyl|radio|song/i) || chans.find(id => id !== talk && id !== game) || chans[chans.length - 1];
  const boards = det.sounds ? det.sounds.boards.filter(b => b.sounds.length) : [];
  return {
    chans, talk, game, media, boards, mics: ['mic', ...state.order.filter(id => id[0] === 'v')],
    mix: [-1, 1].every(side), sounds: boards.flatMap(b => b.sounds), voices: [...(det.voices ? det.voices.own : []), ...hello.ready],
  };
}
const each = (kind, ids, more) => [...new Set(ids.filter(Boolean))].map(of => ({ kind, of, ...more }));
const sliders = (ids, o) => cells(each('slider', ids), { w: 3, most: 2, like: 4, ...o });
const columns4 = (ids, o) => cells(each('strip', ids), { h: 3, like: .3, ...o });
const mutes = (ids, o) => cells(each('mute', ids), { w: 2, most: 4, ...o });
const buttons = (list, o) => cells(list, { w: 2, most: 2, ...o });
const effects = (of, list) => list.map(fx => ({ kind: 'fx', of, fx }));
const mixer = t => t.mix && cells([{ kind: 'mix' }], { w: 3, most: 1, grow: 0 });
const mostly = (list, kind) => list.map(o => ({ kind, num: o.id }));

const LAYOUTS = [
  { id: 'full', name: 'Full mixer', about: 'Every channel and mic, with ChatMix', glyph: 'mixer', make(e, t) {
    const all = state.order, lines = all.length + (t.mix ? 1 : 0);
    return stack([e.cols < 6 && lines <= e.rows ? sliders(all, { w: 4, most: 1 }) : columns4(all, { h: e.rows < 6 ? 3 : 4 }), mixer(t)]);
  } },
  { id: 'gaming', name: 'Gaming', about: 'Game, chat, ChatMix and a large mic mute', glyph: 'sound', make(e, t) {
    const main = [t.game, t.talk, 'master'];
    if (e.cols < 7) return stack([mixer(t), sliders(main), mutes(['mic'], { h: 2, grow: 2 }), mutes(main)]);
    return beside([columns4(main, { share: 3 }), stack([mixer(t), mutes(['mic'], { grow: 3 }), mutes(main)], { share: 4 })], e);
  } },
  { id: 'deck', name: 'Stream deck', about: 'Your sounds, some voices and Stop all', glyph: 'board', make(e, t) {
    const sounds = t.sounds.slice(0, 48), voices = t.voices.slice(0, sounds.length ? 3 + (15 - sounds.length % 6) % 6 : 12);
    return stack([buttons([sounds.length ? { kind: 'stop' } : null, { kind: 'changer' }, ...each('mute', ['mic'])], { w: e.cols < 6 && sounds.length ? 1 : 2, most: 1, grow: 0 }),
      buttons([...mostly(sounds, 'sound'), ...mostly(voices, 'voice')], { most: 3, like: 1.4 })]);
  } },
  { id: 'live', name: 'Streaming', about: 'Your mics, the mix and a sound board', glyph: 'stream', make(e, t) {
    const as = ids => ids.map(id => (state.stream ? 's:' : '') + id), board = t.boards[0];
    const keys = buttons([...each('mute', ['mic']), { kind: 'changer' }, board ? { kind: 'stop' } : null], { w: e.cols < 6 || e.rows < 6 ? 1 : 2, most: 2, grow: 0 });
    const play = board ? cells([{ kind: 'board', num: board.id }], { w: 4, h: 3, most: 6, grow: 2 }) : buttons(mostly(t.voices.slice(0, 6), 'voice'));
    if (e.cols < 7) return stack([keys, sliders(as(t.mics)), play, columns4(as([...t.chans, 'master']))]);
    return beside([columns4(as([...t.mics, ...t.chans, 'master']), { share: 4 }), stack([play, keys], { share: 3 })], e);
  } },
  { id: 'music', name: 'Music', about: 'One large volume, presets and effects', glyph: 'play', make(e, t) {
    if (!t.media) return null;
    const keys = buttons([...each('mute', [t.media]), ...effects(t.media, ['smart', 'spatial'])], { like: 1.3 });
    const eq = buttons(each('preset', [t.media])), bars = cells(each('meter', [t.media]), { w: 2, most: 1, grow: 0 }), all = sliders(['master'], { w: 2, most: 1, grow: 0 }), one = columns4([t.media], { w: 2, share: 2 });
    if (e.cols < 7) return stack([{ ...beside([one, stack([bars, eq, keys], { share: 2 })], { ...e, rows: e.rows - 1 }), most: 99 }, all]);
    return beside([one, stack([bars, eq, keys, all], { share: 5 })], e);
  } },
  { id: 'voices', name: 'Voice changer', about: 'All voices as buttons', glyph: 'changer', make(e, t) {
    return stack([buttons([{ kind: 'changer' }, ...effects('mic', ['sidetone']), ...each('mute', ['mic'])], { w: e.cols < 6 ? 1 : 2, most: 1, grow: 0 }), buttons(mostly(t.voices.slice(0, 60), 'voice'), { like: 1.5 })]);
  } },
  { id: 'call', name: 'Discord call', about: 'Mic, chat, noise and your voice', glyph: 'mic', make(e, t) {
    const more = [stack([sliders([t.talk, 'mic'], { w: 4, most: 1 }), cells([{ kind: 'noise' }], { w: 4, most: 2, grow: .5 }),
      buttons([{ kind: 'changer' }, ...effects('mic', ['sidetone']), ...each('mute', [t.talk]), ...each('preset', ['mic'])], { w: e.rows < 6 ? 1 : 2, like: 2 })], { share: 3 })];
    return e.cols < 7 ? stack([mutes(['mic'], { h: 2, grow: 3 }), ...more]) : beside([mutes(['mic'], { h: 2, share: 2, most: 12 }), ...more], e);
  } },
  { id: 'meters', name: 'Meters', about: 'Level bars only, for a glance', glyph: 'bars', make(e) {
    return cells(each('meter', [...state.order, state.stream ? 's:master' : null]), { h: 2, like: .4 });
  } },
  { id: 'hand', name: 'One-handed', about: 'Large controls low on the screen', glyph: 'phone', make(e, t) {
    return stack([cells(each('meter', state.order.slice(0, e.cols)), { h: e.rows < 6 ? 1 : 2, like: .3, grow: 1 }),
      sliders([t.media, t.talk, t.game], { grow: .6 }), mutes(['mic', 'master'], { h: e.rows < 6 ? 1 : 2, most: 3, grow: 1 })]);
  } },
  { id: 'mutes', name: 'Big buttons', about: 'Nothing but mutes', glyph: 'muted', make() {
    return mutes(state.order, { like: 1.25 });
  } },
];
const readyMade = id => LAYOUTS.find(l => l.id === id);
/** The usual pages follow the channels as well, also once they were saved. */
const known = made => typeof made === 'string' && (readyMade(made) || /^u:(Mixer|Stream|Mic|Presets)$/.test(made)) ? made : undefined;

/** A page as it is on this screen right now. */
function live(p) {
  if (p.made) {
    const l = readyMade(p.made);
    return { ...p, ...l ? readyTiles(l) || { tiles: [] } : { tiles: usual(true).find(u => u.made === p.made).tiles } };
  }
  if (!p.c || p.c === across || p.fill && roomy(p.c) || !p.tiles.length) return p;
  let list = refit(p.tiles, p.c, across);
  if (!p.fill) return { ...p, tiles: list, c: across, r: undefined };
  // It fills this screen too, unless that would squeeze it.
  const lines = list => Math.max(...pack(list, null, across).at.map(o => o.y + o.h)), most = Math.floor((extent().height + 8) / 66);
  if (lines(list) > most) list = lower(list, across, most);
  const n = lines(list);
  return { ...p, tiles: list, c: across, r: n <= most ? clamp(n, 3, 24) : undefined };
}
/** Whether what is shown isn't what it should be any more. */
const stale = () => { const key = p => p && JSON.stringify([p.tiles, p.c, p.r]); return (simple() || at === 'tiles') && !editing && !moving && !!shownPage && tiles.length > 0 && !flat() && key(pages()[page]) !== key(shownPage); };

// ---------------------------------------------------------------- The same page on another screen

/** The narrowest that still looks good, for pages that come from a wider screen. */
const NARROW = { strip: 1, meter: 1, space: 1, slider: 3, mix: 3, label: 3, noise: 4, board: 4 };
/** Lets tiles grow into the gaps beside and below them. */
function snug(list, cols) {
  const at = pack(list, null, cols).at, high = Math.max(...at.map(p => p.y + p.h)), taken = Array.from({ length: high }, () => Array(cols).fill(false));
  const fill = p => { for (let y = p.y; y < p.y + p.h; y++) for (let x = p.x; x < p.x + p.w; x++) taken[y][x] = true; };
  at.forEach(fill);
  for (let more = true; more;) {
    more = false;
    at.forEach((p, i) => {
      if (list[i].kind === 'space') return;
      if (p.x + p.w < cols && Array.from({ length: p.h }, (_, k) => taken[p.y + k][p.x + p.w]).every(t => !t)) { p.w++; more = true; fill(p); }
    });
    if (!more) at.forEach((p, i) => {
      if (more || list[i].kind === 'space' || p.h >= HIGH || p.y + p.h >= high) return;
      if (Array.from({ length: p.w }, (_, k) => taken[p.y + p.h][p.x + k]).every(t => !t)) { p.h++; more = true; fill(p); }
    });
  }
  return list.map((t, i) => ({ ...t, w: at[i].w, h: at[i].h }));
}
/** The same picture in fewer rows, if every tile stays high enough. */
function lower(list, cols, most) {
  const { at } = pack(list, null, cols), high = Math.max(...at.map(p => p.y + p.h)), edge = y => Math.round(y * most / high);
  const flat = list.map((t, i) => ({ ...t, h: edge(at[i].y + at[i].h) - edge(at[i].y) }));
  return flat.every((t, i) => t.h >= Math.min(list[i].h, { strip: 3, board: 2, meter: 2 }[t.kind] || 1)) ? flat : list;
}
function refit(list, from, to) {
  // In proportion as long as nothing gets too narrow, so that it stays the same picture.
  const { at } = pack(list, null, from), edge = x => Math.round(x * to / from);
  const same = list.map((t, i) => ({ t, p: at[i], w: edge(at[i].x + at[i].w) - edge(at[i].x) }));
  if (same.every(o => o.w >= Math.min(o.p.w, NARROW[o.t.kind] || 2))) return same.sort((a, b) => a.p.y - b.p.y || a.p.x - b.p.x).map(o => ({ ...o.t, w: o.w }));
  return snug(list.map((t, i) => ({ ...t, w: Math.min(to, Math.max(Math.min(at[i].w, NARROW[t.kind] || 2), Math.floor(at[i].w * to / from))) })), to);
}

// ---------------------------------------------------------------- Kept layouts

const isHere = t => { const k = KINDS[t.kind]; return k.of ? !!find(t.of) : k.num ? !!thing(k.num, t.num) : true; };
/** What this PC keeps, made sound, and without tiles for what is gone. */
const keptLayouts = () => (det.layouts ? det.layouts.own : []).map(l => {
  const p = clean({ pages: [{ ...l.page, name: l.name }] }).pages[0], here = p.tiles.filter(isHere);
  if (here.length < p.tiles.length && here.length) p.tiles = snug(here, p.c || across);
  return { id: l.id, name: l.name, page: p };
});
function keepSheet() {
  const p = here(), src = editing && editing.src[p.key], same = src && src.tiles === JSON.stringify(p.tiles);
  if (!p.tiles.length) return note('Put something on this page first');
  const from = editing ? same ? src.page : { tiles: p.tiles, c: p.c || across, r: p.r, fill: p.fill } : (layout.pages || usual())[page];
  const kept = { tiles: from.tiles, c: from.c || across, r: from.r, fill: from.fill, made: from.made };
  const name = el('input', { type: 'text', maxlength: 24, value: p.name, 'aria-label': 'Name of the layout' });
  const keep = act(() => { const v = name.value.trim(); if (!v) return note('Give it a name first'); send({ t: 'savelayout', v, page: kept }); closeSheet(); note(`Kept ${v}. It is in the gallery on all your devices`, 4000); });
  sheet('Save as a layout', el('div.hint', {}, 'It is kept on the PC, for all your paired phones and tablets. This page stays as it is.'), name, el('div.actions', {}, el('button.do.main', { onclick: keep }, sign('save'), 'Save')));
}
function renameSheet(l) {
  const name = el('input', { type: 'text', maxlength: 24, value: l.name, 'aria-label': 'Name of the layout' });
  sheet('Rename the layout', name, el('div.actions', {}, el('button.do.main', { onclick: act(() => { const v = name.value.trim(); if (!v) return note('Give it a name first'); send({ t: 'savelayout', id: l.id, v }); gallery(); }) }, 'Rename')));
}

// ---------------------------------------------------------------- Gallery

/** Small pages that show what the real ones would, moving bars included. */
let minis = [];
const mini = p => posed(() => {
  const e = extent(), shown = live(p), inner = el('div.grid.mini', { inert: true });
  const high = shown.fill ? rowFor(e.height, shown.r || e.rows) : cell;
  inner.style.width = e.width + 'px';
  inner.style.setProperty('--cols', shown.fill && shown.c || across);
  inner.style.setProperty('--row', high + 'px');
  const box = el('div.shot', { 'aria-hidden': 'true' }, inner);
  box.style.aspectRatio = `${e.width + 16} / ${e.height + 16}`;
  const all = shown.tiles.map(spec => makeTile(spec, () => {}, shown.fill && shown.c || across));
  inner.append(...all.map(t => t.box));
  minis.push({ box, inner, all, width: e.width });
  return box;
});
/** Once they are on the screen: only then a tile knows its size. */
function showMinis() {
  minis = minis.filter(m => m.box.isConnected);
  for (const m of minis) {
    m.inner.style.transform = `scale(${m.box.clientWidth / (m.width + 16)})`;
    m.all.forEach(t => { t.update(); t.fit(); });
  }
  gather();
}
const updateMinis = () => minis.forEach(m => { if (m.box.isConnected) m.all.forEach(t => t.update()); });

let galleryOpen = false;
function gallery() {
  const card = (p, about, go) => { const b = el('button.card', { onclick: go }, mini(p), el('b', {}, p.name), el('small', {}, about)); b.setAttribute('aria-label', `${p.name}. ${about}`); return b; };
  minis = [];
  const own = keptLayouts().filter(l => l.page.tiles.length), blank = here() && !here().tiles.length;
  const ready = LAYOUTS.map(l => ({ l, p: { name: l.name, made: l.id, fill: true, tiles: [] } })).filter(o => live(o.p).tiles.length);
  const count = n => `${n} ${n === 1 ? 'tile' : 'tiles'}`;
  const parts = [
    own.length ? [el('h3', {}, 'Your layouts'), el('div.cards', {}, own.map(l => card(l.page, count(live(l.page).tiles.length), () => pick(l.page, 'One of your own layouts.', l))))] : null,
    el('h3', {}, own.length ? 'Ready-made' : 'Made from your own channels, sounds and voices'),
    el('div.cards', {}, ready.map(({ l, p }) => card(p, l.about, () => pick(p, `${l.about}. It fits itself to this screen and follows your channels until you edit it.`))),
      blank ? null : el('button.card', { onclick: () => putPage({ name: 'New page', tiles: [] }, {}) }, (() => { const b = el('div.shot.empty', {}, sign('add')), e = extent(); b.style.aspectRatio = `${e.width + 16} / ${e.height + 16}`; return b; })(), el('b', {}, 'Empty page'), el('small', {}, 'Start from nothing'))),
    viewer || blank || !here() ? null : el('div.actions', {}, el('button.do', { onclick: keepSheet }, sign('save'), `Save “${here().name}” as a layout`)),
  ];
  const keep = minis, s = sheet(blank ? 'Choose a layout' : 'Add a page', parts);
  minis = keep;
  s.firstChild.classList.add('gallery');
  galleryOpen = true;
  sheetGone = () => { galleryOpen = false; minis = []; gather(); };
  showMinis();
}
/** One of them, larger, and what to do with it. */
function pick(p, about, own) {
  galleryOpen = false;
  minis = [];
  const now = here(), blank = !now.tiles.length, full = (editing ? editing.pages : layout.pages || usual()).length >= MOST.pages, shot = mini(p), keep = minis;
  const b = (glyph, label, o, kind = '') => el('button.do' + kind, { onclick: () => putPage(p, o), disabled: !o.replace && full }, sign(glyph), label);
  const s = sheet(p.name, shot, el('div.hint', {}, about, full ? ` There are ${MOST.pages} pages already, which is the most.` : ''), el('div.actions', {},
    blank ? [b('check', 'Put it on this page', { replace: true }, '.main'), b('phone', 'And use it as my Basic view', { replace: true, home: true }), b('add', 'Add as a new page', {})]
      : [b('add', 'Add as a new page', {}, '.main'), b('phone', 'Add and use as my Basic view', { home: true }), b('edit', `Replace “${now.name}”`, { replace: true })],
    own && !viewer ? [el('button.do', { onclick: () => renameSheet(own) }, sign('text'), 'Rename'), el('button.do.bad', { onclick: () => ask(`Delete the layout ${own.name}?`, 'Pages that were made from it stay.', 'Delete it', () => { send({ t: 'droplayout', id: own.id }); note(`Deleted ${own.name}`); }) }, sign('remove'), 'Delete')] : null,
    el('button.do', { onclick: gallery }, sign('left'), 'All layouts')));
  minis = keep;
  s.firstChild.classList.add('picked');
  sheetGone = () => { minis = []; gather(); };
  showMinis();
}

/** Adds a page, or puts it in the place of the one that is open. */
function putPage(p, { replace, home: first }) {
  const all = editing ? editing.pages : [...layout.pages || usual()];
  if (!replace && all.length >= MOST.pages) return note(`${MOST.pages} pages is the most`);
  const names = all.filter((_, i) => !replace || i !== page).map(o => o.name);
  let name = p.name;
  for (let n = 2; names.includes(name); n++) name = `${p.name.slice(0, 21)} ${n}`;
  const shown = live(p), made = { name, tiles: copy(shown.tiles), c: shown.c, r: shown.r, fill: p.fill, made: p.made };
  if (editing) {
    const e = { name, tiles: shown.tiles, fill: p.fill, c: shown.c, r: shown.r, key: editing.src.length };
    editing.src.push({ page: made, tiles: JSON.stringify(e.tiles) });
    if (first) all.forEach(o => delete o.home);
    if (first || replace && all[page].home) e.home = true;
    if (replace) all[page] = e; else all.splice(++page, 0, e);
    closeSheet();
    main.scrollTop = 0;
    header(); build();
    return note(`${replace ? 'Replaced with' : 'Added'} ${name}`);
  }
  const old = { pages: layout.pages, basic: layout.basic, page }, was = home(), gone = all[page] && all[page].name;
  if (replace) all[page] = made; else { all.push(made); page = all.length - 1; }
  if (new Blob([JSON.stringify(all)]).size > 60000) { page = old.page; return note('That is too much for one device'); }
  layout.pages = all;
  setHome(first ? page : was);
  closeSheet();
  main.scrollTop = 0;
  header(); build();
  const back = () => {
    if (layout.pages !== all || editing) return quiet();
    Object.assign(layout, { pages: old.pages, basic: old.basic });
    page = old.page;
    save(); header(); build();
    note('Back to how it was');
  };
  note(`${replace ? `Replaced ${gone} with ${name}` : `Added ${name}`}${first ? '. Basic shows it now' : ''}`, 9000, { label: 'Undo', go: back });
}
