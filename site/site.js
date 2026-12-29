const $ = (id) => document.getElementById(id);
document.documentElement.classList.add('js');

/* Folders stay open when they are pressed, for people without a mouse to point with. */
document.querySelectorAll('.folder').forEach((folder) => folder.addEventListener('click', () => {
  folder.setAttribute('aria-pressed', folder.getAttribute('aria-pressed') !== 'true');
}));

/* Each part of a section rises a little as it arrives. */
const seen = new IntersectionObserver((entries) => entries.forEach((e) => {
  if (e.isIntersecting) { e.target.classList.add('in-view'); seen.unobserve(e.target); }
}), { rootMargin: '0px 0px -8% 0px' });
document.querySelectorAll('main > section:not(.hero) > *').forEach((part) => {
  part.classList.add('rise');
  part.style.setProperty('--d', `${([...part.parentElement.children].indexOf(part) % 4) * 0.06}s`);
  seen.observe(part);
});

/* The search box. The files are made and searched in finder.js, which is only fetched once someone gets near it. */
let finder = null, asked = 0;
const el = (tag, className, ...children) => { const node = document.createElement(tag); if (className) node.className = className; node.append(...children); return node; };
const size = (bytes) => { const units = ['B', 'KB', 'MB', 'GB']; let i = 0; while (bytes >= 1024 && i < 3) { bytes /= 1024; i++; } return `${bytes >= 100 || i < 2 ? Math.round(bytes) : bytes.toFixed(1)} ${units[i]}`; };
const SVG = 'http://www.w3.org/2000/svg';
const shapes = { back: 'M0 16A16 16 0 0 1 16 0h48c6 0 10 2 13 6l8 10h95a16 16 0 0 1 16 16v90a16 16 0 0 1-16 16H16a16 16 0 0 1-16-16z', front: 'M0 52h196v70a16 16 0 0 1-16 16H16a16 16 0 0 1-16-16z' };
const types = { pdf: '#c2402a', xlsx: '#17785a', csv: '#17785a', docx: '#2f69b8', psd: '#2f69b8', zip: '#8a6414', mp3: '#17785a', flac: '#17785a', mp4: '#b5432f', mkv: '#b5432f' };

function face(item) {
  if (item.is_dir) {
    const svg = document.createElementNS(SVG, 'svg');
    svg.setAttribute('viewBox', '0 0 196 138');
    svg.setAttribute('class', item.colour ?? 'grey');
    for (const [name, fill] of [['back', '--dark'], ['front', '--light']]) {
      const path = document.createElementNS(SVG, 'path');
      path.setAttribute('d', shapes[name]);
      path.style.fill = `var(${fill})`;
      svg.append(path);
    }
    return svg;
  }
  if (item.picture) return Object.assign(new Image(40, 40), { src: item.picture, alt: '' });
  const ending = item.name.slice(item.name.lastIndexOf('.') + 1).toLowerCase(), box = el('span', 'type', ending.slice(0, 4).toUpperCase());
  if (types[ending]) box.style.background = types[ending];
  return box;
}

/** The name, with the parts that were typed picked out. */
function lit(name, text) {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean).map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  if (!words.length) return [name];
  return name.split(new RegExp(`(${words.join('|')})`, 'i')).map((part, i) => (i % 2 ? el('mark', '', part) : part));
}

function show({ asked: which, text, total, items, took_ms }) {
  if (which !== asked) return;
  const time = took_ms < 1 ? 'under a millisecond' : `${took_ms < 10 ? took_ms.toFixed(1) : Math.round(took_ms)} milliseconds`;
  $('count').replaceChildren(el('strong', '', total ? `${total.toLocaleString('en-GB')} ${total === 1 ? 'match' : 'matches'}` : 'No matches'), ` in ${time}, on your device.`);
  $('found').replaceChildren(...items.map((item) => el('li', '', face(item), el('div', '', el('b', '', ...lit(item.name, text)), el('em', '', item.folder)), el('span', '', size(item.size)))));
}

function start() {
  if (finder) return;
  finder = new Worker('/finder.js', { type: 'module' });
  finder.onmessage = ({ data }) => show(data);
  finder.onerror = () => { $('count').textContent = 'The search couldn\u2019t start in this browser.'; };
}
function search() {
  const text = $('query').value.trim();
  document.querySelectorAll('#tries button').forEach((b) => b.setAttribute('aria-pressed', b.textContent === text));
  asked++;
  if (!text) { $('found').replaceChildren(); $('count').textContent = 'Results show up here as you type.'; return; }
  start();
  finder.postMessage({ asked, text });
}
for (const text of ['lisbon', 'invoice 2025', 'wedding', 'poster final', '.psd']) {
  const b = el('button', '', text);
  b.type = 'button';
  b.onclick = () => { $('query').value = text; search(); };
  $('tries').append(b);
}
$('query').addEventListener('input', search);
$('query').addEventListener('focus', start);
// The first search is already there when the box scrolls into view.
new IntersectionObserver((entries, watcher) => {
  if (!entries.some((e) => e.isIntersecting)) return;
  watcher.disconnect();
  if (!$('query').value) $('query').value = 'lisbon';
  search();
}, { rootMargin: '300px' }).observe($('search'));
