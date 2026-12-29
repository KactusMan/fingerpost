import { ICONS } from './icons.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const win = window.__TAURI__.window?.getCurrentWindow?.() ?? null;

/* Building blocks. File names are untrusted, so everything goes in as text, never as HTML. */

function h(tag, props = {}, ...children) {
  const [name, ...classes] = tag.split('.');
  const el = document.createElement(name || 'div');
  if (classes.length) el.className = classes.filter(Boolean).join(' ');
  for (const [key, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else if (key === 'style') for (const [k, v] of Object.entries(value)) k.startsWith('--') ? el.style.setProperty(k, v) : (el.style[k] = v);
    else if (key === 'value' || key === 'draggable') el[key] = value;
    else el.setAttribute(key, value === true ? '' : value);
  }
  el.append(...children.flat(3).filter((c) => c !== null && c !== undefined && c !== false));
  return el;
}

const SVG = 'http://www.w3.org/2000/svg';
function svg(box, width, height, paths, stretch) {
  const el = document.createElementNS(SVG, 'svg');
  for (const [k, v] of Object.entries({ viewBox: box, width, height, 'aria-hidden': 'true', ...(stretch && { preserveAspectRatio: 'none' }) })) el.setAttribute(k, v);
  for (const [d, fill] of paths) {
    const path = document.createElementNS(SVG, 'path');
    path.setAttribute('d', d);
    if (fill) path.style.fill = fill;
    el.append(path);
  }
  return el;
}
const icon = (name, px = 18) => svg('0 0 256 256', px, px, [[ICONS[name]]]);

const INK = { coral: ['#e2543a', '#ff6a4d'], green: ['#1f9470', '#2bb58a'], sun: ['#d99b22', '#f4b740'], sky: ['#3f7fd3', '#5a9cf0'], grey: ['#79818e', '#9aa2af'] };
const ink = (item) => INK[item.colour] ?? INK.grey;
const BACK = 'M0 16A16 16 0 0 1 16 0h48c6 0 10 2 13 6l8 10h95a16 16 0 0 1 16 16v90a16 16 0 0 1-16 16H16a16 16 0 0 1-16-16z';
const smallFolder = (item, px = 32) => svg('0 0 196 138', px, px * 0.72, [[BACK, ink(item)[0]], ['M0 52h196v70a16 16 0 0 1-16 16H16a16 16 0 0 1-16-16z', ink(item)[1]]], true);

const KIND = {
  folder: ['Folder', '#79818e'], picture: ['Picture', '#5a9cf0'], video: ['Video', '#ff6a4d'], audio: ['Audio', '#2bb58a'],
  document: ['Document', '#f4b740'], archive: ['Archive', '#a07a2c'], program: ['Program', '#8d95a3'], other: ['Other', '#b9c0cb'],
};
const TYPE = { pdf: '#c2402a', xlsx: '#17785a', xls: '#17785a', csv: '#17785a', docx: '#2f69b8', doc: '#2f69b8', pptx: '#b5532a', ppt: '#b5532a', zip: '#8a6414', rar: '#8a6414', '7z': '#8a6414', psd: '#2f69b8', ai: '#a8590c' };
const ext = (name) => (name.lastIndexOf('.') > 0 ? name.slice(name.lastIndexOf('.') + 1).toLowerCase() : '');
const typeColour = (item) => TYPE[ext(item.name)] ?? { audio: '#17785a', archive: '#8a6414', video: '#b5432f', picture: '#2f69b8' }[item.kind] ?? '#5d6571';
const badge = (item) => (ext(item.name).slice(0, 4) || 'file').toUpperCase();
const pictured = (item) => ['picture', 'video', 'program'].includes(item.kind);

export function thumbUrl(id, size) {
  if (window.__DEMO_THUMB__) return window.__DEMO_THUMB__(id, size);
  return `http://thumb.localhost/${id}?s=${size}`;
}

function size(bytes) {
  if (bytes === null || bytes === undefined) return '';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (bytes >= 1024 && i < 4) { bytes /= 1024; i++; }
  return `${bytes >= 100 || i < 2 ? Math.round(bytes) : bytes.toFixed(1)} ${units[i]}`;
}
const count = (n, one, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;
const now = () => Date.now() / 1000;
const YEAR = 365 * 86400;
function ago(secs) {
  const midnight = new Date().setHours(0, 0, 0, 0) / 1000;
  if (secs >= midnight) return 'today';
  if (secs >= midnight - 86400) return 'yesterday';
  const days = Math.ceil((midnight - secs) / 86400);
  if (days < 60) return `${days} days ago`;
  if (days < 730) return `${Math.floor(days / 30)} months ago`;
  return `${Math.floor(days / 365)} years ago`;
}
const cap = (s) => s.charAt(0).toUpperCase() + s.slice(1);
const day = (secs) => new Date(secs * 1000).toLocaleDateString(undefined, { day: 'numeric', month: 'long', year: 'numeric' });
const lastUse = (item) => item.used ?? item.modified;
const isOld = (item) => !item.is_dir && item.used && now() - item.used > YEAR;
function meta(item) {
  const when = item.used ? (isOld(item) ? `not used for ${ago(item.used).replace(' ago', '')}` : `used ${ago(item.used)}`) : `changed ${ago(item.modified)}`;
  return [size(item.size), when].filter(Boolean).join(', ');
}

/* Pictures. If one can't be made, a drawn page takes its place. */

function thumb(item, px, cls = '') {
  const url = pictured(item) && thumbUrl(item.id, px);
  if (!url) return fallback(item, cls);
  return h(`img.${cls}`, { src: url, alt: '', loading: 'lazy', draggable: false, onerror: (e) => e.target.replaceWith(fallback(item, cls)) });
}
const fallback = (item, cls) => (cls === 'th' ? h('i.ft', { style: { '--c': typeColour(item) } }, badge(item)) : drawnPage(item));
const drawnPage = (item) => h('.doc', { style: { '--c': typeColour(item) } }, h('div', {}, h('i'), h('i'), h('i'), h('i'), h('i')), h('em', {}, badge(item)));
const smallPicture = (item) => (item.is_dir ? smallFolder(item) : thumb(item, 64, 'th'));

/* Talking to the engine */

/** Runs a command; a failure is shown to the person and returned as undefined. */
async function call(command, args) {
  try { return (await invoke(command, args)) ?? null; } catch (error) { toast(String(error)); return undefined; }
}

const state = {
  page: 'home', // home, folder, find, pair
  tabs: [],
  tab: 0,
  panes: null,
  places: null,
  listAs: localStorage.getItem('listAs') ?? 'pictures',
  sort: { by: 'name', down: false },
  find: { text: '', kind: '', idle: 0, min: 0, result: null },
  indexed: false,
  peeks: new Map(),
  cut: new Set(),
  jobs: new Map(),
};

/* One folder on screen, with its selection. Used for the main view, both side-by-side halves and results. */

class View {
  constructor(options = {}) {
    Object.assign(this, { listing: null, picked: new Set(), anchor: null, at: null, renaming: null, top: 0, ...options });
  }

  get items() {
    if (this.sorted) return this.sorted;
    const { by, down } = this.fixed ? { by: null } : state.sort;
    const items = [...(this.listing?.items ?? [])];
    const value = { name: null, size: (i) => i.size ?? -1, used: lastUse, changed: (i) => i.modified }[by];
    const names = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
    if (by) items.sort((a, b) => b.is_dir - a.is_dir || (value ? value(a) - value(b) : names.compare(a.name, b.name)) * (down ? -1 : 1) || names.compare(a.name, b.name));
    return (this.sorted = items);
  }

  chosen() { return this.items.filter((i) => this.picked.has(i.id)); }

  show(listing, keep = false) {
    const names = keep && new Set(this.chosen().map((i) => i.name));
    this.listing = listing;
    this.sorted = null;
    if (!keep) { this.top = 0; this.at = null; this.anchor = null; }
    this.picked = new Set(names ? this.items.filter((i) => names.has(i.name)).map((i) => i.id) : []);
  }

  /** Builds the scrolling area. Rows are created as they come into view. */
  build(style) {
    this.style = style;
    this.sheet = h('.sheet');
    this.box = h('.files', {
      tabindex: 0, role: 'listbox', 'aria-multiselectable': 'true', 'aria-label': this.listing?.here?.name ?? 'Results',
      onscroll: () => { this.top = this.box.scrollTop; this.paint(); },
      onclick: (e) => { if (e.target === this.box || e.target === this.sheet) this.choose(null); },
      oncontextmenu: (e) => { if (e.target === this.box || e.target === this.sheet) { e.preventDefault(); this.choose(null); openMenu(e.clientX, e.clientY, this); } },
      onfocusin: () => focusView(this),
      ondragover: (e) => this.canDrop() && dragOver(e, this.listing.here),
      ondrop: (e) => this.canDrop() && dropOn(e, this.listing.here),
    }, this.sheet);
    this.watcher?.disconnect();
    this.watcher = new ResizeObserver(() => this.arrange());
    this.watcher.observe(this.box);
    return this.box;
  }

  canDrop() { return Boolean(this.listing?.here); }

  arrange() {
    if (!this.box?.isConnected) return;
    const width = this.sheet.clientWidth;
    const bands = [];
    let y = this.style === 'tiles' ? 0 : 2;
    const add = (items, across, height, kind) => {
      for (let i = 0; i < items.length; i += across) { bands.push({ items: items.slice(i, i + across), from: i, y, height, across, kind }); y += height; }
    };
    if (this.style === 'tiles') {
      const dirs = this.items.filter((i) => i.is_dir), files = this.items.filter((i) => !i.is_dir);
      add(dirs, Math.max(1, Math.floor(width / 214)), 212, 'dir');
      if (dirs.length) y += 8;
      add(files, Math.max(1, Math.floor((width + 14) / 196)), 196, 'file');
    } else add(this.items, 1, this.style === 'hits' ? 62 : 47, this.style);
    this.bands = bands;
    this.across = Math.max(1, ...bands.map((b) => b.across));
    this.sheet.style.height = `${y + 90}px`;
    this.sheet.replaceChildren();
    this.live = new Map();
    this.box.scrollTop = this.top;
    this.paint();
  }

  paint(fresh = false) {
    if (!this.bands) return;
    if (fresh) { this.sheet.replaceChildren(); this.live = new Map(); }
    const from = this.box.scrollTop - 300, to = this.box.scrollTop + this.box.clientHeight + 300;
    this.bands.forEach((band, n) => {
      const seen = band.y + band.height > from && band.y < to;
      const el = this.live.get(n);
      if (seen && !el) {
        const made = this.style === 'tiles'
          ? h('.band', { style: { top: `${band.y}px`, gridTemplateColumns: `repeat(${band.across}, minmax(0, 1fr))` } }, band.items.map((i) => this.tile(i)))
          : this.line(band.items[0], band.y);
        this.live.set(n, made);
        this.sheet.append(made);
      } else if (!seen && el && !el.contains(document.activeElement)) { el.remove(); this.live.delete(n); }
    });
  }

  mark() {
    for (const el of this.sheet.querySelectorAll('[data-id]')) {
      const id = Number(el.dataset.id);
      el.classList.toggle('on', this.picked.has(id));
      el.classList.toggle('at', this.at === id && this.picked.size !== 1);
      el.setAttribute('aria-selected', this.picked.has(id));
    }
    this.onpick?.();
  }

  props(item) {
    return {
      'data-id': item.id, role: 'option', 'aria-selected': this.picked.has(item.id), 'aria-label': item.name, draggable: this.renaming !== item.id,
      onclick: (e) => { e.stopPropagation(); this.box.focus({ preventScroll: true }); this.choose(item, e); },
      ondblclick: () => openItem(item, this),
      oncontextmenu: (e) => { e.preventDefault(); e.stopPropagation(); if (!this.picked.has(item.id)) this.choose(item); openMenu(e.clientX, e.clientY, this); },
      ondragstart: (e) => { if (!this.picked.has(item.id)) this.choose(item); drag = { ids: this.chosen().map((i) => i.id), drive: letter(this.chosen()[0]) }; e.dataTransfer.effectAllowed = 'copyMove'; e.dataTransfer.setData('text/plain', item.name); },
      ondragend: () => { drag = null; clearDrop(); },
      ondragover: item.is_dir ? (e) => dragOver(e, item) : null,
      ondragleave: item.is_dir ? clearDrop : null,
      ondrop: item.is_dir ? (e) => dropOn(e, item) : null,
    };
  }

  classes(item) { return `${this.picked.has(item.id) ? '.on' : ''}${state.cut.has(item.id) ? '.cut' : ''}`; }

  label(item) {
    if (this.renaming !== item.id) return h('b.clip', { title: item.name }, item.name);
    const field = h('input.name-in', {
      value: item.name, 'aria-label': 'New name', spellcheck: 'false',
      onclick: (e) => e.stopPropagation(), ondblclick: (e) => e.stopPropagation(),
      onkeydown: (e) => { e.stopPropagation(); if (e.key === 'Enter') field.blur(); if (e.key === 'Escape') { field.value = item.name; field.blur(); } },
      onblur: async () => {
        if (this.renaming !== item.id) return;
        this.renaming = null;
        const name = field.value.trim();
        if (name && name !== item.name && (await allowed([item.id], 'Rename')) && (await call('rename', { id: item.id, name }))) return this.again(name);
        this.paint(true);
        this.box.focus({ preventScroll: true });
      },
    });
    requestAnimationFrame(() => { field.focus(); const dot = item.is_dir ? -1 : item.name.lastIndexOf('.'); field.setSelectionRange(0, dot > 0 ? dot : item.name.length); });
    return field;
  }

  tile(item) {
    return h(`.tile.${item.is_dir ? 'dir' : 'file'}${this.classes(item)}`, this.props(item),
      item.is_dir ? bigFolder(item) : h(`.pic${item.kind === 'program' ? '.icon' : ''}`, {}, thumb(item, 256), item.kind === 'video' && h('u', {}, icon('film-strip', 14))),
      this.label(item),
      h(`span.clip${isOld(item) ? '.old' : ''}`, {}, meta(item)));
  }

  line(item, y) {
    if (this.style === 'hits') {
      return h(`.hit${this.classes(item)}`, { ...this.props(item), style: { top: `${y}px` } }, item.is_dir ? smallFolder(item, 40) : smallPicture(item),
        h('.grow', {}, h('b.clip', { title: item.name }, lit(item.name, state.find.text)), h('em.clip.soft', { title: item.folder }, item.folder)), h('span.soft', {}, size(item.size)));
    }
    const most = (this.most ??= Math.max(1, ...this.items.map((i) => i.size ?? 0)));
    return h(`.line${this.classes(item)}`, { ...this.props(item), style: { top: `${y}px` } }, smallPicture(item), this.label(item),
      h('span.sz', {}, h('i', {}, item.size !== null && h('u', { style: { width: `${(100 * item.size) / most}%` } })), size(item.size)),
      h(`span${isOld(item) ? '.old' : ''}`, {}, item.used ? cap(ago(item.used)) : ''), h('span', {}, cap(ago(item.modified))));
  }

  choose(item, e = {}) {
    if (!item) { this.picked.clear(); this.at = null; } else if (e.shiftKey && this.anchor !== null) {
      const ids = this.items.map((i) => i.id);
      const [a, b] = [ids.indexOf(this.anchor), ids.indexOf(item.id)].sort((x, y) => x - y);
      this.picked = new Set(ids.slice(Math.max(0, a), b + 1));
      this.at = item.id;
    } else {
      if (e.ctrlKey || e.metaKey) this.picked.has(item.id) ? this.picked.delete(item.id) : this.picked.add(item.id);
      else this.picked = new Set([item.id]);
      this.anchor = this.at = item.id;
    }
    this.mark();
  }

  /** Moves the selection with the arrow keys, following the grid as it is drawn. */
  step(key, e) {
    const spot = this.bands.findIndex((b) => b.items.some((i) => i.id === this.at));
    if (spot < 0) return this.items[0] && this.reach(this.bands[0].items[0], e);
    const band = this.bands[spot], col = band.items.findIndex((i) => i.id === this.at);
    const flat = this.bands.flatMap((b) => b.items), here = flat.findIndex((i) => i.id === this.at);
    const page = Math.max(1, Math.floor(this.box.clientHeight / band.height));
    const row = (n) => { const b = this.bands[Math.max(0, Math.min(this.bands.length - 1, n))]; return b.items[Math.min(col, b.items.length - 1)]; };
    const to = {
      ArrowLeft: () => flat[Math.max(0, here - 1)], ArrowRight: () => flat[Math.min(flat.length - 1, here + 1)],
      ArrowUp: () => row(spot - 1), ArrowDown: () => row(spot + 1), PageUp: () => row(spot - page), PageDown: () => row(spot + page), Home: () => flat[0], End: () => flat.at(-1),
    }[key]();
    this.reach(to, { shiftKey: e.shiftKey });
  }

  reach(item, e = {}) {
    if (!item) return;
    const band = this.bands.find((b) => b.items.includes(item));
    if (band.y < this.box.scrollTop) this.box.scrollTop = band.y - 6;
    else if (band.y + band.height > this.box.scrollTop + this.box.clientHeight - 90) this.box.scrollTop = band.y + band.height - this.box.clientHeight + 90;
    this.paint();
    this.choose(item, e);
  }

  /** Reads the folder again, keeping what was selected, or selecting `name`. */
  async again(name) {
    if (!this.listing?.here) return state.page === 'find' && search();
    const listing = await invoke('refresh', { id: this.listing.here.id }).catch(() => null);
    if (!listing) return;
    this.show(listing, true);
    this.most = null;
    if (!this.box?.isConnected) return;
    this.arrange();
    const item = name && this.items.find((i) => i.name === name);
    if (item) { this.reach(item); this.box.focus({ preventScroll: true }); }
    this.onread?.();
  }
}

const letter = (item) => (item?.folder || item?.name || '').charAt(0).toUpperCase();

function lit(name, text) {
  const words = text.trim().toLowerCase().split(/\s+/).filter(Boolean), low = name.toLowerCase();
  if (low.length !== name.length) return name;
  const on = new Array(name.length).fill(false);
  for (const w of words) for (let i = low.indexOf(w); i >= 0; i = low.indexOf(w, i + 1)) on.fill(true, i, i + w.length);
  const parts = [];
  for (let i = 0; i < name.length;) { let j = i; while (j < name.length && on[j] === on[i]) j++; parts.push(on[i] ? h('mark', {}, name.slice(i, j)) : name.slice(i, j)); i = j; }
  return parts;
}

/** A folder you can see into: its newest pictures, or drawn pages if it has files but no pictures. */
function bigFolder(item) {
  const [back, front] = ink(item);
  const sheet = (c) => h(`.pk.sh.${c}`, { style: { '--c': back } }, h('i'), h('i'), h('i'));
  const box = h('.fw', {}, svg('0 0 196 138', 168, 118, [[BACK, back]]), svg('0 0 196 78', 168, 67, [['M0 13A13 13 0 0 1 13 0h170a13 13 0 0 1 13 13v49a16 16 0 0 1-16 16H16A16 16 0 0 1 0 62z', front]]));
  const fill = (inside) => {
    if (!inside || !(inside.files || inside.folders)) return;
    const pics = inside.pictures.slice(0, 2).map((p, n) => {
      const url = thumbUrl(p.id, 128);
      return url && h(`img.pk.${n ? 'b' : 'a'}`, { src: url, alt: '', draggable: false, onerror: (e) => e.target.replaceWith(sheet(n ? 'b' : 'a')) });
    }).filter(Boolean);
    box.lastChild.before(...(pics.length === 1 ? [sheet('a'), Object.assign(pics[0], { className: 'pk b' })] : pics.length ? pics : [sheet('a'), sheet('b')]));
  };
  const known = state.peeks.get(item.id);
  if (known) fill(known);
  else if (state.indexed) invoke('look_inside', { id: item.id }).then((v) => { state.peeks.set(item.id, v); fill(v); }, () => {});
  return box;
}

/* Which view the keyboard acts on */

const tab = () => state.tabs[state.tab];
let focused = null;
const focusView = (view) => { focused = view; view.onfocus?.(); };
const current = () => (state.page === 'pair' ? (state.panes.includes(focused) ? focused : state.panes[0]) : state.page === 'find' ? finder : state.page === 'folder' ? tab().view : null);

/* Going places */

function newTab(listing) {
  state.tabs.push({ view: new View(), back: [], ahead: [] });
  state.tab = state.tabs.length - 1;
  if (listing) tab().view.show(listing);
}

async function visit(listing, view = null) {
  if (!listing) return;
  if (view && state.panes?.includes(view)) { view.show(listing); view.most = null; return draw(); }
  if (!state.tabs.length) newTab();
  const t = tab();
  if (t.view.listing && state.page === 'folder') { t.back.push(t.view.listing.here.id); t.ahead = []; }
  t.view.show(listing);
  t.view.most = null;
  state.page = 'folder';
  draw();
  t.view.box?.focus({ preventScroll: true });
}

async function openItem(item, view) {
  if (item.is_dir) visit(await call('open', { id: item.id }), view);
  else await call('launch', { id: item.id });
}

async function travel(from, to) {
  const t = tab();
  if (!t?.[from].length) { if (from === 'back' && state.page !== 'home') { state.page = state.page === 'find' && t?.view.listing ? 'folder' : 'home'; draw(); } return; }
  const listing = await call('open', { id: t[from].pop() });
  if (!listing) return;
  if (t.view.listing) t[to].push(t.view.listing.here.id);
  t.view.show(listing);
  t.view.most = null;
  state.page = 'folder';
  draw();
}
const goBack = () => (state.page === 'find' ? leaveFind() : travel('back', 'ahead'));
async function goUp() {
  const view = current();
  if (view?.listing?.here && view.listing.trail.length > 1) visit(await call('up', { id: view.listing.here.id }), view);
}

/* Side panel */

async function readPlaces() {
  const places = await invoke('places').catch(() => null);
  if (places) { state.places = places; drawSide(); }
}

const mark = () => svg('0 0 64 64', 28, 28, [
  ['M16 0h32a16 16 0 0 1 16 16v32a16 16 0 0 1-16 16H16A16 16 0 0 1 0 48V16A16 16 0 0 1 16 0z', 'var(--ink)'], ['M29 10h6v44h-6z', 'var(--panel)'],
  ['M14 16h29l8 7-8 7H14z', '#ff6a4d'], ['M50 34H27l-8 6.5 8 6.5h23z', 'var(--panel)'],
]);
const PLACE_ICON = { Desktop: 'monitor', Documents: 'file-text', Downloads: 'download-simple', Pictures: 'image', Videos: 'film-strip' };

function segments(drive) {
  const used = drive.total - drive.free;
  const known = drive.parts.filter((p) => p.size > 0).slice(0, 5);
  const rest = Math.max(0, used - known.reduce((t, p) => t + p.size, 0));
  return h('.seg', { 'aria-hidden': 'true' },
    known.map((p) => h('i', { title: `${KIND[p.kind][0]}, ${size(p.size)}`, style: { flex: `${p.size} 0 0`, background: KIND[p.kind][1] } })),
    rest > 0 && h('i', { title: `Everything else, ${size(rest)}`, style: { flex: `${rest} 0 0`, background: known.length ? KIND.other[1] : '#8d95a3' } }),
    h('i', { style: { flex: `${drive.free} 0 0`, background: 'var(--well2)' } }));
}

function drawSide() {
  const { places = [], pinned = [], drives = [] } = state.places ?? {};
  const here = state.page === 'folder' ? tab().view.listing?.here.id : null;
  const go = (item) => async () => { if (state.page === 'pair') return visit(await call('open', { id: item.id }), current()); visit(await call('open', { id: item.id })); };
  const drop = (item) => ({ ondragover: (e) => dragOver(e, item), ondragleave: clearDrop, ondrop: (e) => dropOn(e, item) });
  $('side').replaceChildren(...[
    h('.brand', { 'data-tauri-drag-region': true }, mark(), 'Fingerpost'),
    h(`button.place${state.page === 'home' ? '.on' : ''}`, { onclick: goHome }, icon('house', 20), 'Home'),
    ...places.map((p) => h(`button.place${p.id === here ? '.on' : ''}`, { onclick: go(p), ...drop(p) }, icon(PLACE_ICON[p.name] ?? 'folder', 20), h('span.clip', {}, p.name))),
    pinned.length > 0 && h('h3', {}, 'Pinned'),
    ...pinned.map((p) => h(`button.place${p.id === here ? '.on' : ''}`, {
      onclick: go(p), ...drop(p),
      oncontextmenu: (e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, [['push-pin', 'Unpin', '', () => pin(p, false)]]); },
    }, h('i.dot', { style: { background: ink(p)[1] } }), h('span.clip', {}, p.name))),
    h('.drives', {}, drives.map((d) => h('button.drive', { onclick: go(d.item), ...drop(d.item) },
      h('div', {}, h('b.clip', {}, `${d.label || 'Drive'} (${d.letter}:)`), h('span.soft', {}, `${size(d.free)} left`)), segments(d)))),
  ].filter(Boolean));
}

async function pin(item, on) { if ((await call('pin', { id: item.id, on })) !== undefined) readPlaces(); }

/* The bar along the top */

function crumbs(view, typing = false, label = '') {
  const { trail = [], here } = view?.listing ?? {};
  const box = h('.crumbs', { role: 'navigation', 'aria-label': 'Folder path' });
  const edit = () => {
    const path = trail.length ? [here.folder, here.name].filter(Boolean).join('\\').replace(/\\{2,}/g, '\\') : '';
    const field = h('input', {
      value: path, 'aria-label': 'Go to a folder', spellcheck: 'false', placeholder: 'Type a folder, such as C:\\Users',
      onkeydown: async (e) => { e.stopPropagation(); if (e.key === 'Escape') field.blur(); if (e.key === 'Enter') { const listing = await call('open_path', { text: field.value }); if (listing) { if (!view) state.page = 'home'; visit(listing, view); } } },
      onblur: () => box.replaceWith(crumbs(view, false, label)),
    });
    box.replaceChildren(field);
    requestAnimationFrame(() => { field.focus(); field.select(); });
  };
  box.edit = edit;
  box.addEventListener('dblclick', (e) => { if (e.target === box) edit(); });
  if (typing) edit();
  else if (!trail.length) box.append(h('span.crumb', {}, label));
  else {
    const shown = trail.length > 4 ? [trail[0], null, ...trail.slice(-2)] : trail;
    shown.forEach((item, n) => box.append(...[n > 0 && icon('caret-right', 12), item
      ? h('button.crumb', { title: item.name, onclick: async () => visit(await call('open', { id: item.id }), view), ondragover: (e) => dragOver(e, item), ondragleave: clearDrop, ondrop: (e) => dropOn(e, item) }, item.name)
      : h('span.soft', {}, '\u2026')].filter(Boolean)));
  }
  return box;
}

const round = (name, label, onclick, off = false, extra = '') => h(`button.rb${extra}`, { 'aria-label': label, title: label, onclick, disabled: off }, icon(name));
const button = (name, text, onclick, extra = '', off = false) => h(`button.bt${extra}`, { onclick, disabled: off }, name && icon(name), text);

function bar(middle) {
  const t = tab();
  const field = h('input', {
    id: 'find', type: 'search', placeholder: 'Find anything', 'aria-label': 'Find anything', value: state.page === 'find' ? state.find.text : '', spellcheck: 'false', autocomplete: 'off',
    oninput: (e) => typed(e.target.value),
    onkeydown: (e) => {
      if (e.key === 'Escape') { e.stopPropagation(); leaveFind(); }
      if (e.key === 'ArrowDown' && state.page === 'find') { e.preventDefault(); e.stopPropagation(); finder.box.focus({ preventScroll: true }); finder.step('ArrowDown', e); }
      if (e.key === 'Enter' && state.page === 'find' && finder.items[0]) { e.stopPropagation(); openItem(finder.chosen()[0] ?? finder.items[0]); }
    },
  });
  return h('.bar', { 'data-tauri-drag-region': true },
    round('caret-left', 'Back', goBack, state.page === 'home'),
    round('caret-right', 'Forward', () => travel('ahead', 'back'), !(state.page === 'folder' && t?.ahead.length)),
    middle,
    h('label.search', {}, icon('magnifying-glass'), field, h('kbd', {}, 'Ctrl F')),
    round('arrow-counter-clockwise', 'Undo', (e) => undoList(e.currentTarget), false, '.bare'),
    round('columns', 'Side by side', pairUp, false, '.bare'),
    win && h('.win', {},
      h('button', { 'aria-label': 'Minimise', onclick: () => win.minimize() }, icon('minus', 15)),
      h('button', { 'aria-label': 'Maximise', onclick: () => win.toggleMaximize() }, icon('square', 13)),
      h('button', { 'aria-label': 'Close', onclick: () => win.close() }, icon('x', 15))));
}

function tabStrip() {
  if (state.tabs.length < 2) return null;
  return h('.tabs', { role: 'tablist' }, state.tabs.map((t, n) => h(`.tab${n === state.tab ? '.on' : ''}`, {
    role: 'tab', 'aria-selected': n === state.tab, tabindex: 0, onclick: () => { state.tab = n; state.page = t.view.listing ? 'folder' : 'home'; draw(); }, onauxclick: (e) => e.button === 1 && closeTab(n),
  }, h('span.clip', {}, t.view.listing?.here.name ?? 'Home'), h('button.rb', { 'aria-label': 'Close tab', onclick: (e) => { e.stopPropagation(); closeTab(n); } }, icon('x', 11)))));
}
function closeTab(n) {
  if (state.tabs.length < 2) return;
  state.tabs.splice(n, 1);
  state.tab = Math.min(state.tab > n ? state.tab - 1 : state.tab, state.tabs.length - 1);
  state.page = tab().view.listing ? 'folder' : 'home';
  draw();
}

/* Pages */

let drawn = 0;
async function draw() {
  const mine = ++drawn;
  const page = await { home, folder, find: findPage, pair }[state.page]();
  if (mine !== drawn || !page) return;
  const typing = document.activeElement?.id === 'find' && document.activeElement.selectionStart;
  $('main').replaceChildren(...page.flat().filter(Boolean));
  for (const view of [state.page === 'folder' && tab().view, state.page === 'find' && finder, ...(state.page === 'pair' ? state.panes : [])]) if (view) view.arrange();
  if (typing !== false && state.page === 'find') { $('find')?.focus(); $('find')?.setSelectionRange(typing, typing); }
  drawSide();
  drawDock();
}

function goHome() { state.page = 'home'; draw(); }

async function home() {
  const data = await call('home');
  if (!data) return [tabStrip(), bar(h('.grow'))];
  const open = (item) => () => openItem(item);
  return [tabStrip(), bar(crumbs(null, false, 'Home')),
    h('.title', {}, h('div', {}, h('h1', {}, 'Home'), h('p', {}, data.recent.length ? 'Pick up where you left off' : 'Files you open will show up here'))),
    h('.home.enter', {},
      h('.recent', {}, data.recent.slice(0, 6).map((i) => h('button.tile.file', { onclick: open(i), title: i.name }, h('.pic', {}, thumb(i, 384)), h('b.clip', {}, i.name), h('span.clip', {}, `${i.folder.split('\\').pop() || i.folder}, ${ago(lastUse(i))}`)))),
      h('.halves', {},
        h('section', {}, h('h2', {}, 'Folders you use most'), h('.most', {}, data.folders.slice(0, 6).map((f) => h('button', { onclick: open(f), title: f.folder }, smallFolder(f, 54), h('span', { style: { minWidth: 0 } }, h('b.clip', {}, f.name), h('span.soft', {}, size(f.size))))))),
        h('section', {}, h('h2', {}, 'Drives'), data.drives.map((d) => h('button.drv', { onclick: open(d.item) }, h('div', {}, h('b', {}, `${d.label || 'Drive'} (${d.letter}:)`), h('span.soft', {}, `${size(d.free)} left of ${size(d.total)}`)), segments(d),
          h('p.soft', { style: { marginTop: '7px' } }, d.parts[0] ? `Mostly ${{ picture: 'pictures', video: 'videos', audio: 'audio', document: 'documents', archive: 'archives', program: 'programs', other: 'app and system files' }[d.parts[0].kind]}, ${size(d.parts[0].size)}` : 'Adding up what\u2019s on it')))))),
  ];
}

const sortBy = (by) => { state.sort = { by, down: state.sort.by === by ? !state.sort.down : by !== 'name' }; for (const v of [tab()?.view, ...(state.panes ?? [])]) if (v) v.sorted = null; draw(); };

function folder() {
  const view = tab().view, { here, items, note } = view.listing;
  const pictures = state.listAs === 'pictures';
  const summary = h('p');
  view.onread = () => { const l = view.listing; summary.textContent = [l.items.length ? count(l.items.length, 'item') : 'Empty', size(l.size)].filter(Boolean).join(', '); };
  view.onread();
  view.onpick = drawDock;
  const heads = [['name', 'Name'], ['size', 'Size'], ['used', 'Last used'], ['changed', 'Changed']];
  return [tabStrip(), bar(crumbs(view)),
    h('.title', {}, h('div', {}, h('h1', { title: here.name }, here.name), summary),
      h('.row', {},
        pictures && h('select', { 'aria-label': 'Order', onchange: (e) => { state.sort = { by: null }; sortBy(e.target.value); } }, heads.map(([v, t]) => h('option', { value: v, selected: state.sort.by === v }, { Name: 'By name', Size: 'Largest first', 'Last used': 'Last used first', Changed: 'Newest first' }[t]))),
        h('.swap', {}, h(`button${pictures ? '.on' : ''}`, { 'aria-label': 'Pictures', 'aria-pressed': pictures, onclick: () => listAs('pictures') }, icon('squares-four')), h(`button${pictures ? '' : '.on'}`, { 'aria-label': 'List', 'aria-pressed': !pictures, onclick: () => listAs('list') }, icon('list'))),
        button('plus', 'New folder', () => newFolder(view), '.dk'))),
    note && h(`.note.${note.level}`, {}, icon('eye', 22), h('.grow', {}, h('b', {}, { leave: 'Leave this folder alone', care: 'Take care in here', clearable: 'This can be cleared' }[note.level]), h('p', {}, note.text))),
    !pictures && items.length > 0 && h('.cap', {}, h('span'), heads.map(([v, t]) => h('span', {}, h('button', { onclick: () => sortBy(v), 'aria-sort': state.sort.by === v && (state.sort.down ? 'descending' : 'ascending') }, t)))),
    items.length ? view.build(pictures ? 'tiles' : 'lines') : emptyFolder(view),
    h('div', { id: 'dock' })];
}

function emptyFolder(view) {
  const box = view.build('lines');
  box.append(h('.empty', {}, h('h2', {}, 'This folder is empty'), h('p', {}, 'Drop files here, or paste with Ctrl V.')));
  return box;
}
function listAs(how) { state.listAs = how; localStorage.setItem('listAs', how); draw(); }

/** The strip along the bottom, shown while something is selected. */
function drawDock() {
  const old = document.getElementById('dock');
  const view = state.page === 'folder' ? tab().view : null;
  const chosen = view?.chosen() ?? [];
  document.body.classList.toggle('docked', chosen.length > 0);
  if (!old) return;
  const known = chosen.filter((i) => i.size !== null);
  const total = known.reduce((t, i) => t + i.size, 0);
  const one = chosen.length === 1 && chosen[0];
  old.replaceWith(chosen.length ? h('div.dock', { id: 'dock' },
    h('.grow', {}, h('b.clip', { style: { display: 'block' } }, one ? one.name : count(chosen.length, 'item') + ' selected'), h('span.soft.clip', { style: { display: 'block' } }, one ? `${KIND[one.kind][0]}${one.size !== null ? `, ${size(one.size)}` : ''}` : size(total))),
    button('copy', 'Copy to\u2026', () => sendTo('copy', chosen), '.extra'), button('folder', 'Move to\u2026', () => sendTo('move', chosen), '.extra'), button('trash', 'Delete', () => remove(view)),
    one && button('eye', one.is_dir ? 'Look inside' : 'Preview', () => peek(one), '.dk')) : h('div', { id: 'dock' }));
}

/* Finding */

const finder = new View({ fixed: true });
let waiting, asked = 0;
function typed(text) {
  state.find.text = text;
  if (!text && state.page === 'find' && !state.find.kind && !state.find.idle && !state.find.min) return leaveFind();
  clearTimeout(waiting);
  waiting = setTimeout(search, 40);
}
async function search() {
  const f = state.find, mine = ++asked;
  const result = await call('find', { query: { text: f.text, kind: f.kind || null, min_size: f.min, idle_days: f.idle, limit: 300 } });
  if (!result || mine !== asked) return;
  f.result = result;
  finder.show({ items: result.items });
  if (finder.items[0]) { finder.picked = new Set([finder.items[0].id]); finder.at = finder.anchor = finder.items[0].id; }
  if (state.page !== 'find') { state.page = 'find'; return draw(); }
  $('found').textContent = foundText();
  finder.arrange();
  finder.onpick();
}
function leaveFind() {
  asked++;
  Object.assign(state.find, { text: '', kind: '', idle: 0, min: 0 });
  state.page = tab()?.view.listing ? 'folder' : 'home';
  document.activeElement?.blur();
  draw();
}
function foundText() {
  const { result, text } = state.find;
  if (!result) return '';
  const total = result.total ? count(result.total, 'match', 'matches') : `Nothing found${text ? ` for \u201c${text}\u201d` : ''}`;
  return state.indexed ? total : `${total} so far. Still reading your drives.`;
}

function findPage() {
  const f = state.find;
  const look = h('aside.look', { 'aria-label': 'Preview' });
  let shown = null;
  finder.onpick = async () => {
    const item = finder.chosen().at(-1);
    look.hidden = !item;
    if (!item || shown === item.id) return;
    shown = item.id;
    const d = await invoke('details', { id: item.id }).catch(() => null);
    if (shown === item.id && d) look.replaceChildren(...await about(d));
  };
  const chip = (kind, text) => button(null, text, () => { f.kind = kind; draw(); search(); }, f.kind === kind ? '.dk' : '');
  const pick = (label, key, options) => h('select', { 'aria-label': label, onchange: (e) => { f[key] = Number(e.target.value); search(); } }, options.map(([v, t]) => h('option', { value: v, selected: f[key] === v }, t)));
  setTimeout(() => finder.onpick());
  return [bar(h('.crumbs', {}, h('span.crumb', {}, 'Everywhere'))),
    h('.title', {}, h('div', {}, h('h1', {}, 'Find'), h('p', { id: 'found', 'aria-live': 'polite' }, foundText())),
      h('.row', { style: { flexWrap: 'wrap', justifyContent: 'flex-end' } }, [['', 'Everything'], ['folder', 'Folders'], ['picture', 'Pictures'], ['video', 'Videos'], ['document', 'Documents']].map(([k, t]) => chip(k, t)),
        pick('Size', 'min', [[0, 'Any size'], [10485760, 'Over 10 MB'], [104857600, 'Over 100 MB'], [1073741824, 'Over 1 GB']]),
        pick('Last used', 'idle', [[0, 'Used any time'], [90, 'Not for 3 months'], [365, 'Not for a year'], [730, 'Not for 2 years']]))),
    h('.hits', {}, finder.build('hits'), look)];
}

const facts = (rows) => h('dl.facts', {}, rows.filter((r) => r && r[1]).map(([k, v]) => [h('dt', {}, k), h('dd', {}, v)]));

async function about(d) {
  const { item } = d;
  const top = item.is_dir ? smallFolder(item, 96) : pictured(item) && item.kind !== 'program' && thumbUrl(item.id, 720)
    ? h('img', { src: thumbUrl(item.id, 720), alt: `Preview of ${item.name}`, onerror: (e) => e.target.replaceWith(h('.pic', {}, drawnPage(item))) })
    : h(`.pic${item.kind === 'program' ? '.icon' : ''}`, {}, thumb(item, 256));
  return [top, h('h2', {}, item.name), facts([
    ['Where', item.folder], ['Size', size(item.size)], ['Opened by you', d.opened_by_you && cap(ago(d.opened_by_you))], ['Last used', item.used && cap(ago(item.used))], ['Changed', day(item.modified)], ['Created', day(item.created)],
    ['Open in', d.open_in.join(', ')],
  ]), h('.row', { style: { flexWrap: 'wrap' } }, button(null, 'Open', () => openItem(item), '.dk'), state.page === 'find' && button(null, 'Show in its folder', () => showInFolder(item)))];
}

async function showInFolder(item) {
  const listing = await call('up', { id: item.id });
  if (!listing) return;
  await visit(listing);
  const found = tab().view.items.find((i) => i.name === item.name);
  if (found) tab().view.reach(found);
}

async function peek(item) {
  if (!item.is_dir) {
    const d = await call('details', { id: item.id });
    if (d) say({ title: null, body: h('.look', { style: { padding: 0, background: 'none', maxHeight: 'none' } }, await about(d)), wide: item.kind === 'picture' || item.kind === 'video' });
    return;
  }
  const v = await call('look_inside', { id: item.id });
  if (!v) return;
  const pics = v.pictures.map((p) => ({ p, url: thumbUrl(p.id, 512) })).filter((x) => x.url);
  say({
    title: null, wide: pics.length > 1,
    body: h('.inside', {},
      h('.row', { style: { gap: '18px' } }, smallFolder(item, 62), h('.grow', {}, h('h2.clip', {}, item.name), h('p.soft', {}, [count(v.files, 'file'), v.folders && count(v.folders, 'folder'), size(v.size)].filter(Boolean).join(', ')))),
      pics.length > 0 && h(`.gal.n${pics.length}`, {}, pics.map(({ p, url }) => h('img', { src: url, alt: p.name, title: p.name, onerror: (e) => e.target.remove() }))),
      h('.facts-row', {}, v.biggest && h('dl', {}, h('dt', {}, 'Biggest file'), h('dd', {}, `${v.biggest.name}, ${size(v.biggest.size)}`)), h('dl', {}, h('dt', {}, 'Changed'), h('dd', {}, day(item.modified))))),
    actions: [['Close', null], ['Open', () => openItem(item, current()), true]],
  });
}

/* Side by side */

async function pairUp() {
  if (state.page === 'pair') { state.page = tab()?.view.listing ? 'folder' : 'home'; return draw(); }
  if (!state.panes) {
    const left = tab()?.view.listing ?? (await call('open', { id: state.places.places.find((p) => p.name === 'Documents')?.id ?? state.places.places[0].id }));
    const other = state.places.drives.find((d) => d.letter !== letter(left.here)) ?? state.places.drives[0];
    const right = await call('open', { id: other.item.id });
    if (!left || !right) return;
    state.panes = [left, right].map((l) => { const v = new View(); v.show(l); return v; });
  } else if (tab()?.view.listing) state.panes[0].show(tab().view.listing);
  focused = state.panes[0];
  state.page = 'pair';
  draw();
}

function pair() {
  const pane = (view, other) => {
    const total = h('span.soft.grow.clip');
    const act = (action) => () => { const chosen = view.chosen(); if (chosen.length) transfer(action, chosen.map((i) => i.id), other.listing.here); };
    const buttons = [button('copy', 'Copy across', act('copy')), button(null, 'Move across', act('move'))];
    view.onpick = () => {
      const n = view.picked.size;
      total.textContent = n ? `${n} selected` : `${count(view.items.length, 'item')}`;
      buttons.forEach((b) => (b.disabled = !n));
    };
    const box = view.items.length ? view.build('lines') : emptyFolder(view);
    const el = h(`section.pane${view === focused ? '.now' : ''}`, {}, crumbs(view), box, h('.foot', {}, total, buttons));
    view.onfocus = () => { document.querySelectorAll('.pane').forEach((p) => p.classList.toggle('now', p === el)); };
    view.onread = view.onpick;
    view.onpick();
    return el;
  };
  const [a, b] = state.panes;
  return [bar(h('.crumbs', {}, h('span.crumb', {}, 'Side by side'))), h('.pair', {}, pane(a, b), pane(b, a))];
}

/* Changing things */

/** Asks first when the engine says something is risky. */
async function allowed(ids, action) {
  const answer = await call('check', { ids });
  if (answer === undefined) return false;
  return !answer?.warning || ask(`${action} this?`, answer.warning, `${action} anyway`);
}

async function transfer(action, ids, target) {
  if (action === 'move' && !(await allowed(ids, 'Move'))) return;
  const clash = await settle(await call('clashes', { ids, target: target.id }));
  if (clash) await begin('start', { action, ids, target: target.id, clash });
}

function settle(names) {
  if (!names) return null;
  if (!names.length) return 'keep_both';
  return new Promise((done) => say({
    title: names.length === 1 ? `\u201c${names[0]}\u201d is already there` : `${names.length} of these are already there`,
    body: h('p.soft', {}, 'Replaced files go to the Recycle Bin, so you can get them back.'),
    actions: [['Cancel', () => done(null)], ['Skip', () => done('skip')], ['Replace', () => done('replace')], ['Keep both', () => done('keep_both'), true]], cancel: () => done(null),
  }));
}

async function begin(command, args) {
  const id = await call(command, args);
  if (id !== undefined && id !== null) followed.add(id);
}

async function remove(view) {
  const ids = view.chosen().map((i) => i.id);
  if (ids.length && (await allowed(ids, 'Delete'))) await begin('start', { action: 'recycle', ids, target: null, clash: 'keep_both' });
}

async function newFolder(view) {
  const names = new Set(view.items.map((i) => i.name.toLowerCase()));
  let name = 'New folder';
  for (let n = 2; names.has(name.toLowerCase()); n++) name = `New folder (${n})`;
  const made = await call('new_folder', { id: view.listing.here.id, name });
  if (!made) return;
  await view.again(name);
  if (!view.box?.isConnected || view.box.querySelector('.empty')) await draw();
  startRename(view, view.items.find((i) => i.name === name));
}
function startRename(view, item) { if (item) { view.reach(item); view.renaming = item.id; view.paint(true); } }

async function clip(view, cut) {
  const chosen = view.chosen();
  if (!chosen.length) return;
  if ((await call('clip_copy', { ids: chosen.map((i) => i.id), cut })) === undefined) return;
  state.cut = new Set(cut ? chosen.map((i) => i.id) : []);
  view.paint(true);
  toast(`${chosen.length === 1 ? chosen[0].name : count(chosen.length, 'item')} ready to paste`);
}
async function paste(view) { await begin('clip_paste', { target: view.listing.here.id, clash: 'keep_both' }); state.cut.clear(); }

/** Picks a destination by browsing. */
async function sendTo(action, items) {
  const where = await new Promise((done) => {
    let here = null;
    const list = h('div', { style: { maxHeight: '300px', overflow: 'auto', margin: '0 -8px' } }), title = h('b.clip.grow');
    const go = async (id) => {
      const l = id ? await call('open', { id }) : null;
      if (id && !l) return;
      here = l?.here ?? null;
      title.textContent = here?.name ?? 'Choose a folder';
      up.disabled = !l;
      const parent = l && l.trail.length > 1 ? l.trail.at(-2).id : null;
      up.onclick = () => go(parent);
      const folders = l ? l.items.filter((i) => i.is_dir && !i.hidden) : [...state.places.pinned, ...state.places.places, ...state.places.drives.map((d) => ({ ...d.item, name: `${d.label || 'Drive'} (${d.letter}:)` }))];
      list.replaceChildren(...(folders.length ? folders.map((f) => h('button.place', { type: 'button', onclick: () => go(f.id) }, smallFolder(f, 26), h('span.clip.grow', {}, f.name), icon('caret-right', 14))) : [h('p.soft', { style: { padding: '14px 12px' } }, 'No folders in here')]));
      const main = $('dialog').querySelector('.end .dk');
      if (main) main.disabled = !here;
    };
    const up = h('button.rb', { type: 'button', 'aria-label': 'Up', disabled: true }, icon('arrow-up'));
    say({ title: `${action === 'copy' ? 'Copy' : 'Move'} ${items.length === 1 ? `\u201c${items[0].name}\u201d` : count(items.length, 'item')} to`, body: [h('.row', {}, up, title), list], actions: [['Cancel', () => done(null)], [`${action === 'copy' ? 'Copy' : 'Move'} here`, () => done(here), true]], cancel: () => done(null) });
    go(null);
  });
  if (where) transfer(action, items.map((i) => i.id), where);
}

/* Dragging */

let drag = null;
const clearDrop = () => document.querySelectorAll('.drop').forEach((el) => el.classList.remove('drop'));
const dropAction = (e, item) => (e.ctrlKey ? 'copy' : e.shiftKey || drag.drive === letter(item) ? 'move' : 'copy');
function dragOver(e, item) {
  if (!drag || drag.ids.includes(item.id)) return;
  e.preventDefault();
  e.stopPropagation();
  e.dataTransfer.dropEffect = dropAction(e, item);
  if (!e.currentTarget.classList.contains('files')) { clearDrop(); e.currentTarget.classList.add('drop'); }
}
function dropOn(e, item) {
  if (!drag || drag.ids.includes(item.id)) return;
  e.preventDefault();
  e.stopPropagation();
  const { ids } = drag, action = dropAction(e, item);
  drag = null;
  clearDrop();
  const from = current();
  if (from?.listing?.here?.id === item.id && ids.every((id) => from.items.some((i) => i.id === id)) && action === 'move') return;
  transfer(action, ids, item);
}

/* Right-click */

function showMenu(x, y, rows, extra) {
  const menu = $('menu');
  const close = () => { menu.hidden = true; removeEventListener('pointerdown', outside, true); };
  const outside = (e) => { if (!menu.contains(e.target)) close(); };
  menu.replaceChildren(...rows.map((r) => (r ? h(`button${r[4] ?? ''}`, { role: 'menuitem', onclick: () => { close(); r[3](); } }, icon(r[0]), r[1], r[2] && h('em', {}, r[2])) : h('hr'))), ...(extra ? [extra(close)] : []));
  menu.hidden = false;
  menu.style.left = `${Math.min(x, innerWidth - menu.offsetWidth - 10)}px`;
  menu.style.top = `${Math.max(10, Math.min(y, innerHeight - menu.offsetHeight - 10))}px`;
  menu.onkeydown = (e) => {
    e.stopPropagation();
    if (e.key === 'Escape' || e.key === 'Tab') { e.preventDefault(); close(); current()?.box?.focus({ preventScroll: true }); }
    const all = [...menu.querySelectorAll('button')], n = all.indexOf(document.activeElement);
    if (e.key === 'ArrowDown') all[(n + 1) % all.length].focus();
    if (e.key === 'ArrowUp') all[(n - 1 + all.length) % all.length].focus();
  };
  menu.querySelector('button')?.focus({ preventScroll: true });
  setTimeout(() => addEventListener('pointerdown', outside, true));
}

function openMenu(x, y, view) {
  const chosen = view.chosen(), one = chosen.length === 1 && chosen[0], here = view.listing?.here;
  if (!chosen.length) {
    if (!here) return;
    return showMenu(x, y, [['plus', 'New folder', 'Ctrl Shift N', () => newFolder(view)], ['copy', 'Paste', 'Ctrl V', () => paste(view)], null, ['share-network', 'Show in Windows\u2019 explorer', '', () => call('reveal', { id: here.id })]]);
  }
  const rows = [
    one && ['folder-open', 'Open', 'Enter', () => openItem(one, view)],
    one?.is_dir && ['plus', 'Open in a new tab', '', async () => { const l = await call('open', { id: one.id }); if (l) { newTab(l); state.page = 'folder'; draw(); } }],
    one && ['eye', one.is_dir ? 'Look inside' : 'Preview', 'Space', () => peek(one)],
    !here && one && ['folder', 'Show in its folder', '', () => showInFolder(one)],
    one && null,
    ['copy', 'Copy', 'Ctrl C', () => clip(view, false)],
    ['arrow-elbow-down-left', 'Cut', 'Ctrl X', () => clip(view, true)],
    ['folder', 'Move to\u2026', '', () => sendTo('move', chosen)],
    one && here && ['tag', 'Rename', 'F2', () => startRename(view, one)],
    one?.is_dir && ['push-pin', state.places?.pinned.some((p) => p.id === one.id) ? 'Unpin' : 'Pin to the side', '', () => pin(one, !state.places.pinned.some((p) => p.id === one.id))],
    null,
    one && ['share-network', 'Show in Windows\u2019 explorer', '', () => call('reveal', { id: one.id })],
    ['trash', 'Move to Recycle Bin', 'Del', () => remove(view), '.del'],
  ].filter((r) => r !== false && r !== undefined);
  showMenu(x, y, rows, one?.is_dir && ((close) => h('.inks', { role: 'group', 'aria-label': 'Folder colour' }, ['grey', 'coral', 'green', 'sun', 'sky'].map((c) => h('button', {
    'aria-label': { grey: 'Grey', coral: 'Coral', green: 'Green', sun: 'Yellow', sky: 'Blue' }[c], 'aria-pressed': (one.colour ?? 'grey') === c, style: { background: INK[c][1] },
    onclick: async () => { close(); if ((await call('set_colour', { id: one.id, colour: c === 'grey' ? null : c })) !== undefined) { one.colour = c === 'grey' ? null : c; view.paint(true); readPlaces(); } },
  })))));
}

/* Undo */

async function undoList(anchor) {
  const changes = await call('changes');
  if (!changes) return;
  const box = anchor.getBoundingClientRect();
  if (!changes.length) return toast('Nothing to undo yet');
  showMenu(box.right - 320, box.bottom + 8, changes.slice(0, 12).map((c) => ['arrow-counter-clockwise', c.title, ago(c.when), () => undo(c)]));
}
async function undo(change) {
  const c = change ?? (await call('changes'))?.[0];
  if (!c) return toast('Nothing to undo yet');
  if ((await call('undo', { change: c.id })) !== undefined) { toast(`Undone: ${c.title.charAt(0).toLowerCase()}${c.title.slice(1)}`); refresh(); }
}

/* Work in progress, and short messages */

const followed = new Set();
const cards = new Map();
const past = { copy: 'copied', move: 'moved', recycle: 'moved to the Recycle Bin' };

function onJob(job) {
  const old = state.jobs.get(job.id);
  state.jobs.set(job.id, job);
  if (job.state !== 'running') {
    cards.get(job.id)?.remove();
    cards.delete(job.id);
    if (old?.state !== 'running' && !followed.has(job.id)) return;
    followed.delete(job.id);
    refresh();
    readPlaces();
    if (job.problems.length) return showCard(job);
    if (job.state === 'cancelled') return toast('Stopped. Nothing was left half done.');
    return toast(`${cap(job.title.replace(/^Copying|^Moving|^Deleting/, (w) => ({ Copying: 'Copied', Moving: 'Moved', Deleting: 'Deleted' })[w]))}`, ['Undo', () => undo()]);
  }
  // Quick jobs finish before a card would be worth reading.
  if (cards.has(job.id)) showCard(job);
  else if (!old) setTimeout(() => { const j = state.jobs.get(job.id); if (j.state === 'running') showCard(j); }, 350);
}

function showCard(job) {
  const running = job.state === 'running';
  const part = job.total_bytes ? job.done_bytes / job.total_bytes : job.total_files ? job.done_files / job.total_files : 0;
  const left = job.seconds_left;
  const card = h('.job', {},
    h('header', {}, h('b.grow.clip', {}, running ? job.title : `${count(job.problems.length, 'thing')} couldn\u2019t be ${past[job.action]}`),
      running ? button(null, 'Stop', () => call('cancel', { job: job.id })) : h('button.rb', { 'aria-label': 'Close', onclick: () => { cards.get(job.id)?.remove(); cards.delete(job.id); } }, icon('x', 14))),
    running && h('.meter', { role: 'progressbar', 'aria-valuemin': 0, 'aria-valuemax': 100, 'aria-valuenow': Math.round(part * 100), 'aria-label': job.title }, h('i', { style: { transform: `scaleX(${part})` } })),
    running && h('p.soft', {}, [job.total_bytes ? `${size(job.done_bytes)} of ${size(job.total_bytes)}` : count(job.done_files, 'file'), left && (left < 60 ? 'under a minute left' : `about ${count(Math.round(left / 60), 'minute')} left`)].filter(Boolean).join(', ')),
    job.problems.length > 0 && h('.stuck', {}, job.problems.slice(0, 20).map((p) => h('p', {}, h('b', { style: { display: 'block' } }, p.name), p.why))),
    !running && h('.row', {}, h('span.grow.soft', {}, 'Everything else went through.'), button(null, 'Try again', async () => { cards.get(job.id)?.remove(); cards.delete(job.id); begin('retry', { job: job.id }); })));
  const old = cards.get(job.id);
  if (old) { card.style.animation = 'none'; old.replaceWith(card); } else $('tray').append(card);
  cards.set(job.id, card);
}

let toastTimer;
function toast(message, action) {
  document.querySelector('.toast')?.remove();
  clearTimeout(toastTimer);
  const el = h('.toast', { role: 'status' }, h('span.grow', {}, message), action && button('arrow-counter-clockwise', action[0], () => { el.remove(); action[1](); }));
  $('tray').append(el);
  toastTimer = setTimeout(() => el.remove(), action ? 8000 : 5000);
}

/* Questions */

function say({ title, body, actions = [], cancel, wide }) {
  const dialog = $('dialog');
  if (dialog.open) dialog.close();
  dialog.className = wide ? 'wide' : '';
  const close = (then) => () => { dialog.oncancel = null; dialog.close(); then?.(); };
  dialog.oncancel = () => cancel?.();
  dialog.onclick = (e) => { if (e.target === dialog) { cancel?.(); close()(); } };
  const main = actions.findIndex((a) => a[2]);
  dialog.replaceChildren(h('form', { onsubmit: (e) => { e.preventDefault(); if (main >= 0) close(actions[main][1])(); } }, title && h('h2', {}, title), body,
    h('.end', {}, !actions.length && button(null, 'Close', close()), actions.map(([text, then, strong]) => h(`button.bt${strong ? '.dk' : ''}`, { type: 'button', onclick: close(then) }, text)))));
  dialog.showModal();
  (dialog.querySelector('.end .dk') ?? dialog.querySelector('.end button')).focus();
}
const ask = (title, text, yes) => new Promise((done) => say({ title, body: h('p', {}, text), actions: [['Cancel', () => done(false)], [yes, () => done(true), true]], cancel: () => done(false) }));

/* Keyboard */

let typedName = '', typedAt = 0;
addEventListener('keydown', async (e) => {
  if ($('dialog').open || !$('menu').hidden) return;
  const inField = /INPUT|SELECT|TEXTAREA/.test(e.target.tagName);
  const ctrl = e.ctrlKey || e.metaKey, view = current(), key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  const does = (f) => { e.preventDefault(); f(); };
  if (ctrl && (key === 'f' || key === 'e')) return does(() => { $('find').focus(); $('find').select(); });
  if (ctrl && key === 'l') return does(() => document.querySelector(state.page === 'pair' ? '.pane.now .crumbs' : '.crumbs')?.edit?.());
  if (ctrl && key === 't') return does(() => { newTab(); goHome(); });
  if (ctrl && key === 'w') return does(() => closeTab(state.tab));
  if (ctrl && key === 'Tab') return does(() => { if (state.tabs.length > 1) { state.tab = (state.tab + (e.shiftKey ? state.tabs.length - 1 : 1)) % state.tabs.length; state.page = tab().view.listing ? 'folder' : 'home'; draw(); } });
  if (e.altKey && key === 'ArrowLeft') return does(goBack);
  if (e.altKey && key === 'ArrowRight') return does(() => travel('ahead', 'back'));
  if (e.altKey && key === 'ArrowUp') return does(goUp);
  if (inField) return;
  if (ctrl && key === 'z') return does(() => undo());
  if (key === 'F5') return does(refresh);
  if (key === 'Backspace') return does(goBack);
  if (key === 'Escape') return does(() => (state.page === 'find' ? leaveFind() : view?.choose(null)));
  if (!view) return;
  const chosen = view.chosen(), here = view.listing?.here;
  if (/^(Arrow|Page|Home$|End$)/.test(key) && view.items.length && !e.altKey) return does(() => { view.box.focus({ preventScroll: true }); view.step(key, e); });
  if (ctrl && key === 'a') return does(() => { view.picked = new Set(view.items.map((i) => i.id)); view.mark(); });
  if (ctrl && key === 'c') return does(() => clip(view, false));
  if (ctrl && key === 'x') return does(() => clip(view, true));
  if (ctrl && key === 'v' && here) return does(() => paste(view));
  if (ctrl && e.shiftKey && key === 'n' && here) return does(() => newFolder(view));
  if (key === 'Delete') return does(() => remove(view));
  if (e.target.tagName === 'BUTTON') return;
  if (key === 'Enter' && chosen.length) return does(() => (chosen.length === 1 ? openItem(chosen[0], view) : chosen.filter((i) => !i.is_dir).slice(0, 15).forEach((i) => openItem(i))));
  if (key === 'F2' && chosen.length === 1 && here) return does(() => startRename(view, chosen[0]));
  if (key === ' ' && chosen.length === 1 && now() - typedAt > 1) return does(() => peek(chosen[0]));
  if (e.key.length === 1 && !ctrl && !e.altKey) {
    typedName = now() - typedAt > 1 ? key : typedName + key;
    typedAt = now();
    const found = view.items.find((i) => i.name.toLowerCase().startsWith(typedName));
    if (found) does(() => view.reach(found));
  }
});
addEventListener('mouseup', (e) => { if (e.button === 3) goBack(); if (e.button === 4) travel('ahead', 'back'); });
addEventListener('contextmenu', (e) => { if (!/INPUT/.test(e.target.tagName)) e.preventDefault(); });

/* Keeping up with the disk */

function refresh() {
  state.peeks.clear();
  if (state.page === 'home') return draw();
  const views = state.page === 'pair' ? state.panes : state.page === 'folder' ? [tab().view] : [];
  if (state.page === 'find') return search();
  for (const view of views) if (view.renaming === null) view.again().then(() => { if (view.box?.querySelector('.empty') ? view.items.length : !view.items.length) draw(); });
}

let settleTimer;
listen('job', ({ payload }) => onJob(payload));
listen('changed', ({ payload }) => {
  const seen = state.page === 'pair' ? state.panes : state.page === 'folder' ? [tab().view] : [];
  if (seen.some((v) => v.listing?.here.id === payload.folder)) { clearTimeout(settleTimer); settleTimer = setTimeout(refresh, 250); }
});
listen('index', ({ payload }) => {
  if (payload.ready && !state.indexed) { state.indexed = true; readPlaces(); refresh(); }
  if ($('found')) $('found').textContent = foundText();
});

(async () => {
  const progress = await invoke('index_progress').catch(() => null);
  state.indexed = Boolean(progress?.ready);
  await readPlaces();
  newTab();
  draw();
})();
