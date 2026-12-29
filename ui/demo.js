// Stands in for the Rust engine on the website, with a made-up laptop that belongs to nobody. The desktop app never
// loads this file. It answers every command in API.md, and its numbers add up because they are added up.
const KB = 1024, MB = 1024 * KB, GB = 1024 * MB, DAY = 86400;
const now = () => Math.floor(Date.now() / 1000);
const START = now(), MIDNIGHT = Math.floor(new Date().setHours(0, 0, 0, 0) / 1000);
const ago = (days) => Math.floor(START - days * DAY);
const today = (minutes) => Math.max(MIDNIGHT + 60, START - minutes * 60);
let seed = 20261;
const random = () => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const pick = (list) => list[Math.floor(random() * list.length)];

/* ---------- Files and folders ---------- */

const KINDS = {};
for (const [kind, names] of Object.entries({
  picture: 'jpg jpeg png gif webp bmp tif tiff heic avif svg ico psd ai raw cr2 cr3 nef arw dng', video: 'mp4 mkv mov avi wmv webm m4v mpg mpeg',
  audio: 'mp3 wav flac aac m4a ogg wma opus', document: 'pdf doc docx xls xlsx csv ppt pptx txt md rtf odt epub',
  archive: 'zip rar 7z tar gz tgz xz iso', program: 'exe msi msix bat cmd ps1 lnk dll',
})) for (const name of names.split(' ')) KINDS[name] = kind;
const kindOf = (name) => { const dot = name.lastIndexOf('.'); return (dot >= 0 && KINDS[name.slice(dot + 1).toLowerCase()]) || 'other'; };

/** Everything there is; an item's id is its place in this list plus one. */
const all = [], lower = [];
let names = null; // every name in one piece, for searching; made again after something changes
function make(parent, name, dir, size, used, modified, created) {
  const node = { id: all.length + 1, name, parent, dir, kind: dir ? 'folder' : kindOf(name), size, used, modified, created, files: dir ? 0 : 1, kids: dir ? [] : null, gone: false, system: Boolean(parent?.system), photo: null };
  all.push(node);
  lower.push(name.toLowerCase());
  names = null;
  parent?.kids.push(node);
  return node;
}
const folder = (parent, name, extra) => Object.assign(make(parent, name, true, 0, null, ago(400), ago(500)), extra);
const file = (parent, name, size, used, modified = used, extra = null) => Object.assign(make(parent, name, false, Math.round(size), used, modified, Math.min(used, modified)), extra);

/** Many files at once, whose sizes come to exactly `total`. */
function fill(parent, count, total, name, days = [1, 700], photos = null) {
  const weights = Array.from({ length: count }, () => 0.15 + random() ** 3 * 4), sum = weights.reduce((a, b) => a + b, 0);
  let left = Math.round(total);
  for (let i = 0; i < count; i++) {
    const size = i === count - 1 ? left : Math.floor((total * weights[i]) / sum);
    left -= size;
    const used = days[0] + random() * (days[1] - days[0]), node = file(parent, name(i), size, ago(used), ago(used + random() * 40));
    if (photos && /\.(jpe?g|png|heic|mp4|mov|mkv)$/.test(node.name)) node.photo = photos[i % photos.length];
  }
}
const pad = (n, width = 4) => String(n).padStart(width, '0');
const hex = (length) => { let s = ''; while (s.length < length) s += Math.floor(random() * 16).toString(16); return s; };
/** Each photograph comes whole and as two closer crops, so a folder of them has some variety. */
const shots = (...ids) => ['', 'b', 'c'].flatMap((crop) => ids.map((id) => `${id}${crop}`));

const C = folder(null, 'C:', { drive: { letter: 'C', label: 'Windows', total: 237 * GB } });
const D = folder(null, 'D:', { drive: { letter: 'D', label: 'Media', total: 931 * GB } });
const windows = folder(C, 'Windows', { system: true }), programs = folder(C, 'Program Files', { system: true }), programs86 = folder(C, 'Program Files (x86)', { system: true });
const programData = folder(C, 'ProgramData', { system: true, hidden: true }), users = folder(C, 'Users'), sam = folder(users, 'Sam');
file(C, 'hiberfil.sys', 12.7 * GB, ago(1), ago(1), { hidden: true, system: true });
file(C, 'pagefile.sys', 4.8 * GB, today(300), today(300), { hidden: true, system: true });
const [desktop, documents, downloads, pictures, videos] = ['Desktop', 'Documents', 'Downloads', 'Pictures', 'Videos'].map((name) => folder(sam, name));
const appData = folder(sam, 'AppData', { system: true, hidden: true });

/* Documents */
const harbour = folder(documents, 'Harbour rebrand', { colour: 'coral' }), lisbon = folder(documents, 'Lisbon trip', { colour: 'green' });
const contracts = folder(documents, 'Contracts', { colour: 'sun' }), kitchen = folder(documents, 'Kitchen quotes', { colour: 'sky' });
const showreel = file(documents, 'showreel-final.mp4', 1.2 * GB, today(12), ago(1), { photo: '1015' });
const skyline = file(documents, 'skyline-bw.jpg', 8.4 * MB, today(95), today(130), { photo: '238' });
file(documents, 'tax-return-2026.pdf', 4.8 * MB, ago(21));
const budget = file(documents, 'budget.xlsx', 640 * KB, today(50), today(55));
const cover = file(documents, 'cover-option-b.png', 12 * MB, today(160), today(170), { photo: '1069' });
file(documents, 'site-photos.zip', 311 * MB, ago(152));
const meeting = file(documents, 'meeting-notes.docx', 92 * KB, ago(6));
const draft = file(documents, 'draft-2.docx', 48 * KB, ago(0.3), ago(3));

const cliffs = file(harbour, 'cliffs-02.jpg', 9.1 * MB, today(28), today(60), { photo: '1050' });
for (const [name, photo, size, days] of [['harbour-cafe.jpg', '437', 7.2, 1], ['cliffs-01.jpg', '1050b', 8.7, 2], ['harbour-cafe-wide.jpg', '437c', 7.9, 3], ['fjord-reference.jpg', '1015c', 9.6, 4]]) file(harbour, name, size * MB, ago(days), ago(days + 1), { photo });
const drafts = folder(harbour, 'Drafts'), logos = folder(harbour, 'Logos'), shoot = folder(harbour, 'Photo shoot');
file(drafts, 'edit-v3.psd', 940 * MB, today(20), today(22), { openIn: 'Photoshop' });
for (const [name, size, days] of [['edit-v2.psd', 870, 5], ['edit-v1.psd', 610, 12], ['signage-mockup.psd', 480, 8], ['brand-guidelines-draft.pdf', 46, 2]]) file(drafts, name, size * MB, ago(days));
fill(logos, 38, 96 * MB, (i) => `harbour-logo-${pick(['mark', 'wordmark', 'stacked', 'white', 'mono'])}-${pad(i + 1, 2)}.${pick(['svg', 'png', 'ai'])}`, [1, 40]);
file(harbour, 'timeline.xlsx', 88 * KB, ago(3));
file(harbour, 'client-feedback.docx', 210 * KB, ago(1));
fill(shoot, 280, 0, (i) => `harbour-${pad(i + 1, 3)}.jpg`, [2, 30], shots('1050', '437', '1015'));

file(lisbon, 'lisbon-day-1.mp4', 1.1 * GB, ago(398), ago(409), { photo: '401' });
fill(lisbon, 5, 0.72 * GB, (i) => `lisbon-${['tram-ride', 'balloon-flight', 'harbour-walk', 'old-town', 'last-evening'][i]}.mp4`, [399, 402], ['188c', '401b', '1050c', '164b', '1050']);
for (const [name, size, photo, days] of [['lisbon-canal.jpg', 6.2, '164', 396], ['lisbon-balloon.jpg', 5.1, '401', 396.2], ['lisbon-cliffs.jpg', 7.7, '1050', 396.4], ['lisbon-rooftops.jpg', 5.9, '188', 396.6]]) file(lisbon, name, size * MB, ago(days), ago(409), { photo });
fill(lisbon, 244, 0, (i) => `lisbon-${pad(i + 5, 3)}.jpg`, [397, 412], shots('164', '401', '1050', '188'));

fill(contracts, 34, 212 * MB, (i) => `${['harbour-trust', 'northlight', 'oak-and-finch', 'tidewater', 'studio-lease', 'photographer'][i % 6]}-contract-${2021 + (i % 6)}${i > 5 ? `-v${Math.floor(i / 6) + 1}` : ''}.${i % 4 ? 'pdf' : 'docx'}`, [4, 300]);
[['worktop-quote.pdf', 3.1], ['fitted-kitchen-estimate.pdf', 6.4], ['plumber-quote.pdf', 1.2], ['tiles-shortlist.xlsx', 0.3], ['kitchen-floor-plan.pdf', 5.8], ['paint-samples.docx', 1.2]].forEach(([name, size], i) => file(kitchen, name, size * MB, ago(61 + i * 3)));

/* Desktop, Downloads, Pictures, Videos */
const clients = folder(desktop, 'Client work', { colour: 'sky' }), invoices = folder(desktop, 'Invoices', { colour: 'sun' });
const NOUNS = ['poster', 'brochure', 'menu', 'homepage', 'newsletter', 'banner', 'label', 'catalogue', 'invite', 'business-card', 'booklet', 'packaging', 'flyer', 'report', 'presentation', 'moodboard', 'storyboard', 'price-list'];
const STAGES = ['draft', 'final', 'v2', 'v3', 'print', 'web', 'approved', 'notes', 'export', 'proof'];
const work = (i) => `${pick(NOUNS)}-${pick(STAGES)}-${pad(i + 1, 3)}.${pick(['psd', 'png', 'jpg', 'pdf', 'ai', 'docx', 'png', 'jpg'])}`;
[['Northlight Bakery', 2.7, shots('437')], ['Oak and Finch', 2.2, shots('1043')], ['Tidewater Sailing', 3.1, shots('1050', '1015')], ['Juniper Yoga', 1.6, shots('401')]].forEach(([name, size, photos], i) => fill(folder(clients, name), 460, size * GB, work, i ? [3, 260] : [0.4, 60], photos));
fill(invoices, 119, 83.9 * MB, (i) => `invoice-${2024 + Math.floor(i / 48)}-${pad((i % 48) + 1, 3)}.pdf`, [2, 700]);
file(invoices, 'lisbon-hotel-receipt.pdf', 96 * KB, ago(390));
for (const [name, size, days] of [['to-do.txt', 2 * KB, 0.3], ['Fingerpost.lnk', 2 * KB, 0.1], ['map-to-the-venue.png', 1.4 * MB, 9], ['packing-list.docx', 34 * KB, 44]]) file(desktop, name, size, ago(days));

const quote = file(contracts, 'quote.pdf', 420 * KB, ago(0.2));
for (const [name, size, days] of [['ubuntu-24.04-desktop-amd64.iso', 5.8 * GB, 233], ['holiday-photos-from-mum.zip', 2.4 * GB, 88], ['obs-studio-installer.exe', 154 * MB, 301], ['lisbon-flights.pdf', 310 * KB, 414], ['boarding-pass.pdf', 180 * KB, 411], ['figtree-font.zip', 1.1 * MB, 30], ['bank-statement-november.pdf', 220 * KB, 24], ['recipe-lemon-cake.pdf', 1.9 * MB, 12], ['lecture-recording.mp4', 1.3 * GB, 140], ['tenancy-agreement.pdf', 2.6 * MB, 330]]) file(downloads, name, size, ago(days));
fill(downloads, 610, 7.2 * GB, (i) => `${pick(['manual', 'ticket', 'receipt', 'wallpaper', 'template', 'song-demo', 'setup', 'form', 'map', 'poster', 'icons', 'report', 'timetable', 'voucher', 'ebook', 'statement'])}-${1000 + i * 7}.${pick(['pdf', 'zip', 'png', 'exe', 'docx', 'jpg', 'msi', 'pdf', 'csv', 'epub', 'mp3'])}`, [1, 640]);

[['Norway 2025', 11.2, 1900, ['1015', '1036']], ['Winter in Prague', 7.4, 1200, ['188']], ['Yosemite', 8.9, 1500, ['1043']], ['New York', 6.2, 1100, ['238']], ['Belgium weekend', 4.1, 800, ['164']], ['Wildlife', 5.6, 900, ['582', '1069']], ['Coast walks', 6.8, 1300, ['1050']], ['Montreal', 3.3, 700, ['437']]]
  .forEach(([name, size, count, ids], i) => fill(folder(pictures, name), count, size * GB, (n) => `IMG_${pad(2000 + n)}.jpg`, [20 + i * 55, 60 + i * 80], shots(...ids)));
fill(folder(pictures, 'Screenshots'), 640, 1.1 * GB, (i) => `Screenshot ${pad(i + 1, 3)}.png`, [0.5, 500]);
[['fox-in-snow.jpg', '582', 6.6], ['jellyfish.jpg', '1069', 4.9], ['mountain-camp.jpg', '1036', 8.2], ['balloon-morning.jpg', '401', 5.5]].forEach(([name, photo, size], i) => file(pictures, name, size * MB, ago(5 + i * 9), ago(100 + i * 50), { photo }));
file(videos, 'lisbon-day-2.mp4', 1.9 * GB, ago(399), ago(408), { photo: '188' });
for (const [name, size, days, photo] of [['garden-timelapse.mp4', 0.9, 70, '1043'], ['birthday-2026.mp4', 1.6, 130, '401'], ['ferry-crossing.mov', 1.2, 210, '1015'], ['aquarium.mp4', 0.7, 260, '1069']]) file(videos, name, size * GB, ago(days), ago(days + 5), { photo });
fill(folder(videos, 'Screen recordings'), 24, 1.4 * GB, (i) => `recording-${pad(i + 1, 2)}.mkv`, [8, 400]);

/* Some code, for people who write it */
const SOURCE = ['index', 'utils', 'button', 'parser', 'router', 'theme', 'types', 'config', 'helpers', 'client', 'server', 'layout', 'format', 'cache', 'events'];
const code = folder(sam, 'code');
for (const [name, count, idle] of [['weather-app', 170, 301], ['portfolio', 130, 12]]) {
  const project = folder(code, name), modules = folder(project, 'node_modules', { system: true });
  file(project, 'package.json', 2 * KB, ago(idle));
  file(project, 'README.md', 3 * KB, ago(idle));
  fill(folder(project, 'src'), 60, 2.2 * MB, (i) => `${pick(SOURCE)}-${i + 1}.ts`, [idle, idle + 80]);
  for (let i = 0; i < 20; i++) fill(folder(modules, `${pick(['fast', 'tiny', 'lib', 'node', 'web'])}-${pick(SOURCE)}-${i + 1}`), count, count * 160 * KB, (n) => `${pick(SOURCE)}${n}.${pick(['js', 'ts', 'map', 'json', 'md'])}`, [idle, 400]);
}

/* AppData: 41 folders in Local */
const local = folder(appData, 'Local'), roaming = folder(appData, 'Roaming');
const blob = (i) => `f_${pad(i.toString(16), 6)}`;
const sdk = folder(folder(local, 'Android'), 'Sdk');
for (const [name, size, count] of [['system-images', 6.8, 260], ['platforms', 2.1, 900], ['build-tools', 1.3, 500], ['emulator', 1.2, 340]]) fill(folder(sdk, name), count, size * GB, (i) => `${pick(['android', 'arm64', 'x86', 'render', 'core'])}-${i + 1}.${pick(['jar', 'img', 'dll', 'xml'])}`, [398, 420]);
fill(folder(folder(folder(local, 'Google'), 'Chrome'), 'Cache'), 5200, 6.8 * GB, blob, [0.1, 60]);
for (const [name, size, count, days, namer] of [
  ['npm-cache', 5.2, 6400, [6, 300], () => hex(24)], ['Spotify', 3.8, 1300, [0.2, 90], () => `${hex(16)}.file`],
  ['Temp', 2.6, 1500, [0.1, 200], () => `${pick(['tmp', '~DF', 'msi', 'setup'])}${hex(6)}.${pick(['tmp', 'log', 'cab'])}`],
  ['Packages', 1.9, 900, [0.1, 60], blob], ['Programs', 1.6, 700, [1, 30], (i) => `${pick(SOURCE)}-${i}.${pick(['dll', 'exe', 'dat'])}`],
]) fill(folder(local, name), count, size * GB, namer, days);
'Adobe,Affinity,Audacity,Blender,Calibre,CrashDumps,D3DSCache,Discord,Dropbox,Epic Games,Figma,GIMP,GitHub Desktop,Inkscape,JetBrains,Krita,Lightroom,Logitech,Microsoft,Mozilla,Notion,NVIDIA,OBS Studio,OneDrive,Obsidian,Opera,Paint,PeerDistRepub,Postman,Publishers,Slack,Steam,Teams,Zoom'.split(',')
  .forEach((name, i) => fill(folder(local, name), 110, (0.92 - i * 0.022) * GB, (n) => `${pick(['data', 'index', 'state', 'session', 'cache'])}-${n}.${pick(['db', 'bin', 'json', 'log'])}`, [0.2 + (i % 7), 40 + i * 9]));
for (const name of ['Code', 'Slack', 'Spotify', 'Figma', 'Notion', 'Zoom']) fill(folder(roaming, name), 220, 0.45 * GB, (n) => `${pick(['settings', 'storage', 'profile', 'backup'])}-${n}.${pick(['json', 'db', 'log'])}`, [0.2, 120]);

/* Windows and programs */
const LETTERS = ['net', 'win', 'api', 'sys', 'dev', 'ms', 'wmi', 'usb', 'blue', 'crypt', 'print', 'audio', 'dwm', 'shell', 'kernel'], ENDS = ['core', 'svc', 'host', 'base', 'util', 'ext', 'cfg', 'mgr', 'ui', 'res'];
const library = (i) => `${pick(LETTERS)}${pick(ENDS)}${i}.${pick(['dll', 'dll', 'dll', 'exe', 'sys', 'mui'])}`;
fill(folder(windows, 'System32'), 9000, 9.2 * GB, library, [0.1, 200]);
fill(folder(windows, 'SysWOW64'), 3000, 2.1 * GB, library, [0.1, 200]);
fill(folder(windows, 'Installer'), 320, 3.6 * GB, () => `${hex(7)}.msi`, [30, 900]);
fill(folder(windows, 'Fonts'), 340, 0.4 * GB, (i) => `font${pad(i, 3)}.ttf`, [1, 400]);
const winsxs = folder(windows, 'WinSxS');
[['Adobe Photoshop', 4.9], ['Blender Foundation', 1.4], ['Cities Skylines', 9.8], ['Google', 1.1], ['Microsoft Office', 3.2], ['OBS Studio', 0.5], ['Affinity', 1.8]].forEach(([name, size], i) => fill(folder(programs, name), 640, size * GB, library, [i % 3 ? 14 + i * 30 : 0.2, 420]));
for (const [name, size] of [['Steam', 1.7], ['Microsoft', 1.2], ['Common Files', 0.5]]) fill(folder(programs86, name), 420, size * GB, library, [1, 300]);
fill(folder(programData, 'Package Cache'), 380, 2.4 * GB, () => `${hex(12)}.cab`, [20, 600]);

/* D: is the big, slow drive */
const archive = folder(D, 'Archive'), backups = folder(D, 'Backups'), photos = folder(D, 'Photos'), music = folder(D, 'Music'), films = folder(D, 'Home videos');
for (const [year, size, count] of [[2024, 41, 520], [2025, 63, 640]]) {
  const at = folder(archive, `${year} projects`);
  for (const name of ['Mill Lane Museum', 'Corner Bookshop', 'Fernhill Farm', 'Quayside Hotel', 'Little Atlas']) fill(folder(at, name), count, (size / 5) * GB, work, [200, 900], shots('437', '1050', '1043'));
}
file(archive, 'old-invoices-2023.zip', 640 * MB, ago(690));
for (let year = 2012; year <= 2024; year++) fill(folder(photos, String(year)), 1250, (8 + (year % 5)) * GB, (i) => `${year}-${pad(1 + Math.floor(i / 105), 2)}-${pad(i + 1)}.${i % 9 ? 'jpg' : 'heic'}`, [150, 1500], shots(...[['1015', '1036'], ['188', '164'], ['1043'], ['238', '437'], ['1050', '401'], ['582', '1069']][year % 6]));
const WORDS = ['Lantern', 'Harbour', 'Slow', 'Winter', 'Paper', 'Copper', 'Evening', 'Window', 'Garden', 'River', 'Summer', 'Quiet', 'Northern', 'Orchard', 'Static', 'Tide', 'Train', 'Letter', 'Rooftop', 'Marble'];
for (let i = 0; i < 40; i++) fill(folder(music, `The ${WORDS[i % 20]} ${['Lanterns', 'Rivers', 'Orchards'][i % 3]}${i >= 20 ? ' Live' : ''}`), 170, 0.9 * GB, (n) => `${pad((n % 12) + 1, 2)} ${pick(WORDS)} ${pick(WORDS)} ${n + 1}.${n % 6 ? 'mp3' : 'flac'}`, [3, 1200]);
fill(films, 96, 171 * GB, (i) => `${pick(['wedding', 'birthday', 'school-play', 'summer-holiday', 'first-steps', 'garden', 'christmas', 'football-match'])}-${2010 + (i % 15)}-${pad(i + 1, 2)}.mkv`, [90, 2000], shots('1015', '401', '1043', '188'));

/* The last few folders are sized so that everything comes to what it should, with exactly 100,000 files. */
const measure = (node) => (node.dir ? node.kids.reduce((sum, kid) => sum + measure(kid), 0) : node.size);
function sizePhotos(parent, whole, target) {
  const list = parent.kids.filter((kid) => !kid.dir && !kid.size), spare = Math.round(target) - measure(whole);
  const weights = list.map(() => 0.6 + random()), sum = weights.reduce((a, b) => a + b, 0);
  let left = spare;
  list.forEach((node, i) => { node.size = i === list.length - 1 ? left : Math.floor((spare * weights[i]) / sum); left -= node.size; });
}
sizePhotos(shoot, harbour, 6.1 * GB);
sizePhotos(lisbon, lisbon, 3.4 * GB);
const fileCount = all.reduce((n, node) => n + !node.dir, 0) - 1; // draft-2.docx is in the Recycle Bin, so it isn't counted
let filesLeft = 100000 - fileCount;
const spaceLeft = (root, free) => Math.round(root.drive.total - free * GB) - measure(root);
const saved = Math.floor(filesLeft * 0.35);
fill(backups, saved, spaceLeft(D, 402), (i) => `${pick(['laptop', 'phone', 'old-pc', 'photos', 'documents'])}-backup-${pad(i + 1, 5)}.${pick(['bak', 'zip', 'tib', 'bak'])}`, [40, 800]);
filesLeft -= saved;
let left = spaceLeft(C, 6.1);
for (let parts = 60; parts > 0; parts--) {
  const files = Math.floor(filesLeft / parts), size = Math.round(left / parts);
  fill(folder(winsxs, `amd64_${pick(LETTERS)}-${pick(ENDS)}_${hex(12)}`), files, size, library, [5, 700]);
  filesLeft -= files; left -= size;
}
function addUp(node) {
  for (const kid of node.kids ?? []) {
    addUp(kid);
    node.size += kid.size; node.files += kid.files; node.used = Math.max(node.used ?? 0, kid.used); node.modified = Math.max(node.modified, kid.modified);
  }
}
addUp(C);
addUp(D);

/* ---------- Helpers ---------- */

const listeners = {};
const emit = (name, payload) => (listeners[name] ?? []).forEach((f) => f({ event: name, payload }));
const changed = (node) => node && setTimeout(() => emit('changed', { folder: node.id }), 30);
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const get = (id) => { const node = all[id - 1]; if (!node || node.gone) throw 'It isn\u2019t there any more.'; return node; };
const getFolder = (id) => { const node = get(id); if (!node.dir) throw 'That\u2019s a file, so it can\u2019t be opened as a folder.'; return node; };
const rootOf = (node) => { while (node.parent) node = node.parent; return node; };
const pathOf = (node) => (node.parent ? `${node.parent.parent ? pathOf(node.parent) : node.parent.name}\\${node.name}` : `${node.name}\\`);
const trailOf = (node) => { const list = []; for (; node; node = node.parent) list.unshift(node); return list; };
const inside = (node, outer) => { for (; node; node = node.parent) if (node === outer) return true; return false; };
const walk = (node, visit) => { visit(node); node.kids?.forEach((kid) => walk(kid, visit)); };
const named = (parent, name, except) => parent.kids.find((kid) => kid !== except && kid.name.toLowerCase() === name.toLowerCase());
const item = (node) => ({
  id: node.id, name: node.name, folder: node.parent ? pathOf(node.parent) : '', kind: node.kind, is_dir: node.dir, size: node.size,
  modified: node.modified, created: node.created, used: node.dir ? null : node.used, hidden: Boolean(node.hidden), colour: node.colour ?? null,
});

const binned = { C: 0, D: 0 }; // what's in the Recycle Bin still takes up room
const freeOn = (root) => root.drive.total - root.size - binned[root.drive.letter];
let parts = null;

function attach(node, parent) {
  if (parent.gone) throw `The folder ${parent.name} isn\u2019t there any more.`;
  if (named(parent, node.name)) throw `Something else called ${node.name} is there now.`;
  node.parent = parent;
  parent.kids.push(node);
  walk(node, (n) => { n.gone = false; });
  for (let up = parent; up; up = up.parent) { up.size += node.size; up.files += node.files; }
  parent.modified = now(); parts = null; changed(parent);
}
function detach(node) {
  if (node.gone) throw `${node.name} isn\u2019t there any more.`;
  const { parent } = node;
  parent.kids.splice(parent.kids.indexOf(node), 1);
  walk(node, (n) => { n.gone = true; });
  for (let up = parent; up; up = up.parent) { up.size -= node.size; up.files -= node.files; }
  parent.modified = now(); parts = null; changed(parent);
}
const shift = (node, to) => { const from = node.parent; detach(node); try { attach(node, to); } catch (why) { attach(node, from); throw why; } };
const bin = (node) => { const { letter } = rootOf(node).drive; detach(node); binned[letter] += node.size; };
const unbin = (node) => { attach(node, node.parent); binned[rootOf(node).drive.letter] -= node.size; };
function relabel(node, name) {
  node.name = name; lower[node.id - 1] = name.toLowerCase(); names = parts = null;
  if (!node.dir) node.kind = kindOf(name);
}
/** "photo.jpg" becomes "photo (2).jpg", or the next number that is free. */
function freeName(parent, name) {
  const dot = name.lastIndexOf('.'), stem = dot > 0 ? name.slice(0, dot) : name, end = dot > 0 ? name.slice(dot) : '';
  let n = 2;
  while (named(parent, `${stem} (${n})${end}`)) n++;
  return `${stem} (${n})${end}`;
}
function goodName(parent, typed, except) {
  const name = String(typed ?? '').trim();
  if (!name) throw 'Type a name first.';
  if (/[\\/:*?"<>|]/.test(name)) throw 'Windows doesn\u2019t allow \\ / : * ? " < > | in names.';
  if (name.endsWith('.')) throw 'Windows doesn\u2019t allow a name to end with a full stop.';
  if (/^(con|prn|aux|nul|com\d|lpt\d)(\..*)?$/i.test(name)) throw 'Windows keeps that name for itself.';
  if (named(parent, name, except)) throw `There\u2019s already something called ${name} here.`;
  return name;
}

const INSTALLED = 'Your installed programs. Uninstall the ones you don\u2019t need from Settings instead of deleting their folders.';
const NOTES = [
  [windows, 'leave', 'This is Windows itself. Deleting things here can stop the PC from starting.'],
  [programs, 'care', INSTALLED], [programs86, 'care', INSTALLED],
  [programData, 'leave', 'Data that apps share between everyone who uses this PC.'],
  [sdk.parent, 'clearable', 'Tools that Android Studio downloaded. You can remove them if you no longer build Android apps.'],
  ['Temp', 'clearable', 'Scratch files that apps made and forgot. Leave anything from the last week, in case it\u2019s still in use.'],
  ['npm-cache', 'clearable', 'Packages npm keeps in case they\u2019re needed again. The next install downloads what it needs.'],
  ['node_modules', 'clearable', 'Packages a project downloaded. \u201cnpm install\u201d brings them back.'],
  [appData, 'leave', 'Apps keep their settings, sign-ins and saved data here.'],
];
function noteOn(node) {
  for (let at = node; at; at = at.parent) for (const [where, level, text] of NOTES) if (at === where || at.name === where) return { level, text };
  return null;
}
const listing = (node) => ({
  here: item(node), trail: trailOf(node).map(item), size: node.size, note: noteOn(node),
  items: [...node.kids].sort((a, b) => b.dir - a.dir || a.name.localeCompare(b.name, 'en', { numeric: true })).map(item),
});
function drives() {
  parts ??= [C, D].map((root) => {
    const sums = {};
    walk(root, (node) => { if (!node.dir) sums[node.kind] = (sums[node.kind] ?? 0) + node.size; });
    return Object.entries(sums).map(([kind, size]) => ({ kind, size })).sort((a, b) => b.size - a.size);
  });
  return [C, D].map((root, i) => ({ item: item(root), ...root.drive, free: freeOn(root), parts: index.ready ? parts[i] : [] }));
}

/* ---------- The list of every file ---------- */

const index = { ready: false, files: 0 };
let indexing = false;
async function buildIndex() {
  if (indexing) return;
  indexing = true;
  for (let i = 1; i < 8; i++) { await wait(90); index.files = Math.floor((C.files + D.files) * i / 8); emit('index', { ...index }); }
  await wait(90);
  Object.assign(index, { ready: true, files: C.files + D.files });
  emit('index', { ...index });
}

const isLetter = (code) => (code > 96 && code < 123) || (code > 47 && code < 58) || code > 127;
function find({ text = '', kind = null, min_size = 0, idle_days = 0, limit = 100 }) {
  const began = performance.now(), words = text.toLowerCase().trim().split(/\s+/).filter(Boolean), first = words[0];
  const latest = idle_days ? now() - idle_days * DAY : Infinity, most = limit || 100, best = [];
  let total = 0;
  names ??= lower.join('\n');
  // The longest word is looked for in one long run of names; the others are checked where it turns up.
  const rarest = words.reduce((a, b) => (b.length > a.length ? b : a), ''), others = words.filter((word) => word !== rarest);
  search: for (let i = 0, start = 0; i < all.length; start += lower[i].length + 1, i++) {
    if (rarest) {
      const hit = names.indexOf(rarest, start);
      if (hit < 0) break;
      while (start + lower[i].length < hit) { start += lower[i].length + 1; i++; }
    }
    const name = lower[i];
    for (const word of others) if (!name.includes(word)) continue search;
    const node = all[i];
    if (node.gone || !node.parent || (kind && node.kind !== kind) || node.size < min_size || node.used > latest) continue;
    total++;
    // Your own files before Windows'; names that start with it, then words that do; then the biggest or the latest used.
    const at = first ? name.indexOf(first) : -1;
    const score = (node.system ? 0 : 8) + (at === 0 ? 4 : at > 0 && !isLetter(name.charCodeAt(at - 1)) ? 2 : 0) + node.dir + (min_size || idle_days ? node.size / (1000 * GB) : (node.used - 1.4e9) / 1e9);
    if (best.length === most && score <= best[most - 1].score) continue;
    let low = 0, high = best.length;
    while (low < high) { const middle = (low + high) >> 1; if (best[middle].score >= score) low = middle + 1; else high = middle; }
    best.splice(low, 0, { score, node });
    if (best.length > most) best.pop();
  }
  return { total, items: best.map(({ node }) => item(node)), took_ms: Math.round((performance.now() - began) * 10) / 10 };
}

/* ---------- Changes, and stepping back through them ---------- */

let changes = [], nextChange = 1;
const record = (title, undo, when = now()) => changes.unshift({ id: nextChange++, title, when, undo });
bin(draft);
record('Moved draft-2.docx to the Recycle Bin', () => unbin(draft), ago(0.2));
record('Moved quote.pdf to Contracts', () => shift(quote, downloads), ago(0.1));

/* ---------- Copying, moving and deleting ---------- */

let photoshopOpen = true, clipboard = null, nextJob = 1;
const jobs = new Map();
const isOpen = (node) => photoshopOpen && Boolean(node.openIn);
const openWithin = (node) => { let open = null; walk(node, (n) => { if (isOpen(n)) open = n; }); return open; };
const whyNot = (open, node = open) => ({ name: node.name, why: `${node === open ? 'It\u2019s' : `${open.name} inside it is`} open in ${open.openIn}. Close it there and try again.` });
const say = (nodes) => (nodes.length === 1 ? nodes[0].name : `${nodes.length} ${nodes.every((n) => n.dir) ? 'folders' : nodes.some((n) => n.dir) ? 'items' : 'files'}`);
const readable = (bytes) => (bytes >= GB ? `${(bytes / GB).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / MB))} MB`);
const publicJob = ({ id, action, state, title, done_bytes, total_bytes, done_files, total_files, seconds_left, problems }) => ({ id, action, state, title, done_bytes, total_bytes, done_files, total_files, seconds_left, problems });

/** A copy that isn't anywhere yet. Open files are left out and noted. */
function copyOf(node, name, stuck) {
  const copy = Object.assign(make(null, name, node.dir, node.dir ? 0 : node.size, node.used, node.modified, now()), { colour: node.colour, photo: node.photo, hidden: node.hidden, gone: true });
  for (const kid of node.kids ?? []) {
    if (isOpen(kid)) { stuck.push({ node: kid, into: copy }); continue; }
    const made = copyOf(kid, kid.name, stuck);
    made.parent = copy; copy.kids.push(made); copy.size += made.size; copy.files += made.files;
  }
  return copy;
}
/** Moves what it can, and leaves an open file where it was along with the folders it is in. */
function moveInto(node, into, name, stuck, steps) {
  if (isOpen(node)) { stuck.push({ node, into }); return; }
  let from = node.parent;
  if (openWithin(node)) {
    const made = Object.assign(make(null, name, true, 0, node.used, node.modified, now()), { colour: node.colour });
    attach(made, into);
    steps.push(() => { if (!made.gone && !made.kids.length) detach(made); });
    node.leftBehind = true;
    for (const kid of [...node.kids]) moveInto(kid, made, kid.name, stuck, steps);
    return;
  }
  const was = node.name;
  detach(node);
  relabel(node, name);
  attach(node, into);
  steps.push(() => { const to = node.parent; detach(node); relabel(node, was); try { attach(node, from); } catch (why) { relabel(node, name); attach(node, to); throw why; } });
  // Once the last file has followed, the folders that were waiting for it can go too.
  while (from.leftBehind && !from.kids.length) { const empty = from, above = from.parent; detach(empty); steps.push(() => attach(empty, above)); from = above; }
}

function begin(action, tasks, clash) {
  const nodes = tasks.map((task) => task.node), { into } = tasks[0];
  if (nodes.some((node) => !node.parent)) throw 'A whole drive can\u2019t be copied, moved or deleted.';
  let quick = action === 'recycle';
  if (into) {
    for (const { node, into: to } of tasks) {
      if (inside(to, node)) throw `${node.name} can\u2019t go inside itself.`;
      if (action === 'move' && node.parent === to) throw `${node.name} is already in ${to.name}.`;
    }
    const root = rootOf(into), needs = nodes.reduce((sum, n) => sum + (action === 'move' && rootOf(n) === root ? 0 : n.size), 0);
    if (needs > freeOn(root)) throw `There isn\u2019t enough room on ${root.name} This needs ${readable(needs)}, and ${readable(freeOn(root))} is free.`.replace(': This', ':. This');
    quick = action === 'move' && !needs;
  }
  const [doing, did] = { copy: ['Copying', 'Copied'], move: ['Moving', 'Moved'], recycle: ['Moving', 'Moved'] }[action], where = ` to ${into?.name ?? 'the Recycle Bin'}`;
  const job = {
    id: nextJob++, action, clash, state: 'running', title: `${doing} ${say(nodes)}${where}`, problems: [], stuck: [], stop: false, seconds_left: null,
    done_bytes: 0, total_bytes: nodes.reduce((sum, n) => sum + n.size, 0), done_files: 0, total_files: nodes.reduce((sum, n) => sum + n.files, 0),
  };
  jobs.set(job.id, job);
  run(job, tasks, quick ? 300 : Math.min(8000, 700 + 2300 * Math.log10(1 + job.total_bytes / (60 * MB))), (done) => `${did} ${say(done)}${where}`);
  return job.id;
}

/** Does one of the things a job was asked to do. Returns true if any of it went through. */
function perform(job, task, undo) {
  const { node, into } = task, stuck = [], fail = (problem) => { job.stuck.push(task); job.problems = [...job.problems, problem]; return false; };
  if (node.gone || into?.gone) return fail({ name: node.name, why: 'It isn\u2019t there any more.' });
  const open = openWithin(node);
  if (job.action === 'recycle') {
    if (open) return fail(whyNot(open, node));
    bin(node); undo.push(() => unbin(node));
    return true;
  }
  if (open === node) return fail(whyNot(node));
  let { name } = node;
  const there = named(into, name);
  if (there && job.clash === 'skip') return false;
  if (there && job.clash === 'replace' && there !== node) {
    const busy = openWithin(there);
    if (busy) return fail({ name, why: `It couldn\u2019t be replaced, because ${busy.name} is open in ${busy.openIn}.` });
    bin(there); undo.push(() => unbin(there));
  } else if (there) name = freeName(into, name);
  if (job.action === 'copy') {
    const copy = copyOf(node, name, stuck);
    attach(copy, into); undo.push(() => { if (!copy.gone) bin(copy); });
  } else moveInto(node, into, name, stuck, undo);
  job.stuck.push(...stuck);
  job.problems = [...job.problems, ...stuck.map((s) => whyNot(s.node))];
  return true;
}

async function run(job, tasks, ms, title) {
  const steps = Math.max(2, Math.round(ms / 160)), done = [], undo = [];
  let next = 0, passed = 0;
  await wait(20);
  emit('job', publicJob(job));
  for (let step = 1; step <= steps; step++) {
    await wait(ms / steps);
    if (job.stop) break;
    const share = step / steps;
    job.done_bytes = Math.floor(job.total_bytes * share);
    job.done_files = Math.floor(job.total_files * share);
    job.seconds_left = step < 3 ? null : Math.ceil(((1 - share) * ms) / 1000);
    while (next < tasks.length && (step === steps || job.done_bytes >= passed + tasks[next].node.size)) {
      const task = tasks[next++];
      passed += task.node.size;
      if (perform(job, task, undo)) done.push(task.node);
    }
    // An open file is mentioned as soon as it is reached, while the rest carries on.
    const open = share > 0.4 && next < tasks.length && !job.problems.length && openWithin(tasks[next].node);
    if (step < steps) emit('job', open ? { ...publicJob(job), problems: [whyNot(open)] } : publicJob(job));
  }
  if (!job.stop) {
    job.done_bytes = job.total_bytes - job.stuck.reduce((sum, s) => sum + s.node.size, 0);
    job.done_files = job.total_files - job.stuck.reduce((sum, s) => sum + s.node.files, 0);
  }
  job.state = job.stop ? 'cancelled' : 'done';
  job.seconds_left = null;
  if (undo.length) record(title(done), () => { while (undo.length) { undo.at(-1)(); undo.pop(); } });
  emit('job', publicJob(job));
}

/* ---------- Commands ---------- */

const only = (what) => `This is the browser demo, so it can\u2019t ${what}. The Windows app does.`;
const here = (list) => list.filter((node) => !node.gone).map(item);
let pinned = [clients, lisbon, invoices];
const commands = {
  home: () => ({ recent: here([showreel, cliffs, budget, skyline, cover, meeting]), folders: here([harbour, invoices, clients, downloads, contracts, kitchen]), drives: drives() }),
  places: () => ({ places: here([desktop, documents, downloads, pictures, videos]), pinned: here(pinned), drives: drives() }),
  open: ({ id }) => listing(getFolder(id)),
  open_path({ text }) {
    const home = 'C:\\Users\\Sam';
    const typed = String(text ?? '').trim().replaceAll('"', '').replaceAll('/', '\\').replace(/^(~|%userprofile%)/i, home).replace(/^%localappdata%/i, `${home}\\AppData\\Local`).replace(/^%appdata%/i, `${home}\\AppData\\Roaming`);
    if (!typed) throw 'Type a folder, such as C:\\Users.';
    const steps = typed.split('\\').filter(Boolean);
    let at = [C, D].find((root) => root.name === steps[0]?.toUpperCase());
    if (at) steps.shift(); else at = sam;
    for (const step of steps) at = at?.dir ? named(at, step) : null;
    if (!at) throw `There\u2019s no folder at ${typed}`;
    if (!at.dir) throw `${at.name} is a file, not a folder.`;
    return listing(at);
  },
  up: ({ id }) => { const node = get(id); return listing(node.parent ?? node); },
  refresh: ({ id }) => listing(getFolder(id)),
  look_inside({ id }) {
    const node = get(id), found = new Map(), views = new Map();
    let folders = 0, biggest = null;
    walk(node, (n) => {
      if (n.dir) { folders += n !== node; return; }
      if (!biggest || n.size > biggest.size) biggest = n;
      if (n.kind !== 'picture' || !n.photo) return;
      if (!views.has(n.photo)) views.set(n.photo, n);
      // One of each photograph, and the whole of it rather than a crop.
      const which = parseInt(n.photo, 10), shown = found.get(which);
      if (!shown || n.photo.length < shown.photo.length) found.set(which, n);
    });
    // Where there is only one, the closer views of it stand in for others.
    const shown = found.size === 1 ? views : found;
    return { item: item(node), pictures: [...shown.values()].slice(0, 6).map(item), files: node.files, folders, size: node.size, biggest: biggest && item(biggest) };
  },
  details({ id }) { const node = get(id); return { item: item(node), path: pathOf(node), opened_by_you: node.dir || node.system || node.used === node.created ? null : node.used, open_in: isOpen(node) ? [node.openIn] : [] }; },
  find: ({ query }) => find(query),
  index_progress: () => { buildIndex(); return { ...index }; },

  launch: ({ id }) => { get(id); throw only('open files'); },
  reveal: ({ id }) => { get(id); throw only('open File Explorer'); },
  rename({ id, name }) {
    const node = get(id), was = node.name;
    if (!node.parent) throw 'A drive can\u2019t be renamed here.';
    const open = openWithin(node);
    if (open) throw `${open.name} is open in ${open.openIn}. Close it there first.`;
    const wanted = goodName(node.parent, name, node);
    if (wanted === was) return item(node);
    relabel(node, wanted); changed(node.parent);
    record(`Renamed ${was} to ${wanted}`, () => {
      if (node.gone) throw `${node.name} isn\u2019t there any more.`;
      if (named(node.parent, was, node)) throw `Something else called ${was} is there now.`;
      relabel(node, was); changed(node.parent);
    });
    return item(node);
  },
  new_folder({ id, name }) {
    const parent = getFolder(id), node = make(null, goodName(parent, name), true, 0, now(), now(), now());
    node.system = parent.system;
    attach(node, parent);
    record(`Made the folder ${node.name}`, () => { if (node.kids.length) throw `${node.name} has things in it now, so it was left alone.`; detach(node); });
    return item(node);
  },
  check({ ids }) {
    for (const node of ids.map(get)) {
      const note = noteOn(node);
      if (!node.parent) return { warning: `${node.name} is a whole drive.` };
      if (node === users || node === sam) return { warning: 'This holds everything in your account.' };
      if (note && note.level !== 'clearable') return { warning: note.text };
      if (!note && node.system) return { warning: `Windows is using ${node.name}.` };
    }
    return { warning: null };
  },
  clashes: ({ ids, target }) => { const to = getFolder(target); return ids.map(get).filter((node) => named(to, node.name)).map((node) => node.name); },
  start({ action, ids, target, clash }) {
    if (!ids?.length) throw 'Choose something first.';
    const into = action === 'recycle' ? null : getFolder(target), nodes = ids.map(get);
    // A file inside a folder that is also picked goes along with it.
    return begin(action, nodes.filter((node) => !nodes.some((other) => other !== node && inside(node, other))).map((node) => ({ node, into })), clash ?? 'keep_both');
  },
  cancel: ({ job }) => { const found = jobs.get(job); if (found) found.stop = true; },
  retry({ job }) {
    const old = jobs.get(job), tasks = old?.stuck.filter((task) => !task.node.gone && !task.into?.gone) ?? [];
    if (!tasks.length) throw 'There\u2019s nothing left to try again.';
    photoshopOpen = false; // Sam closed it
    const id = begin(old.action, tasks, old.clash);
    old.stuck = [];
    return id;
  },
  jobs_now: () => [...jobs.values()].reverse().map(publicJob),
  changes: () => changes.map(({ id, title, when }) => ({ id, title, when })),
  undo({ change }) {
    const entry = changes.find((c) => c.id === change);
    if (!entry) throw 'That has already been undone.';
    entry.undo();
    changes = changes.filter((c) => c !== entry);
  },
  clip_copy: ({ ids, cut }) => { clipboard = { nodes: ids.map(get), cut: Boolean(cut) }; },
  clip_paste({ target, clash }) {
    const ids = clipboard?.nodes.filter((node) => !node.gone).map((node) => node.id) ?? [];
    if (!ids.length) throw 'There are no files to paste.';
    const id = commands.start({ action: clipboard.cut ? 'move' : 'copy', ids, target, clash });
    if (clipboard.cut) clipboard = null;
    return id;
  },
  set_colour: ({ id, colour }) => { getFolder(id).colour = colour ?? null; },
  pin: ({ id, on }) => { const node = getFolder(id); pinned = pinned.filter((n) => n !== node); if (on) pinned.push(node); },
};

window.__DEMO_THUMB__ = (id) => { const photo = all[id - 1]?.photo; return photo ? new URL(`photos/${photo}.jpg`, import.meta.url).href : null; };
window.__TAURI__ = {
  core: { invoke: async (name, args = {}) => { if (!commands[name]) throw only('do that'); return structuredClone(commands[name](args)); } },
  event: { listen: async (name, f) => { (listeners[name] ??= []).push(f); return () => { listeners[name] = listeners[name].filter((other) => other !== f); }; } },
};
