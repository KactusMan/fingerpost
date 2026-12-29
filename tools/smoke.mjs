// Walks through the interface on the made-up laptop. Run through drive.mjs with headless Chrome while
// tools/serve.mjs is running. Throws on the first thing that is wrong.
const BASE = process.env.SITE_URL ?? 'http://localhost:4823';
export default async ({ run, until, wait, send }) => {
  const check = (ok, what) => { if (!ok) throw new Error(what); console.log('ok', what); };
  const text = (s) => run(`document.querySelector(${JSON.stringify(s)})?.innerText ?? ''`);
  const press = (s, words) => run(`(() => { const b = [...document.querySelectorAll(${JSON.stringify(s)})].find((b) => b.innerText.includes(${JSON.stringify(words)})); if (!b) throw new Error('nothing to press: ' + ${JSON.stringify(words)}); b.click(); })()`);
  const key = (name, extra = {}) => run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(name)}, bubbles: true, cancelable: true, ...${JSON.stringify(extra)} }))`);
  const item = (name) => `document.querySelector('[role=option][aria-label=${JSON.stringify(name)}]')`;
  const choose = async (name) => { await run(`${item(name)}.click()`); await wait(150); };
  const has = (name) => run(`!!${item(name)}`);
  const place = async (name) => { await press('.place', name); await until(`document.querySelector('h1')?.innerText === ${JSON.stringify(name)}`, 5000); await wait(400); };
  const toast = (words) => until(`[...document.querySelectorAll('.toast, .job')].some((t) => t.innerText.includes(${JSON.stringify(words)}))`, 20000);
  const load = async () => { await send('Page.navigate', { url: `${BASE}/app/` }); await wait(300); await until(`document.querySelectorAll('.drives .seg i').length > 6`, 10000); await wait(400); };
  const copyToArchive = async () => {
    await press('.dock button', 'Copy to'); await wait(200);
    await press('dialog .place', 'Media'); await wait(200);
    await press('dialog .place', 'Archive'); await wait(200);
    await press('dialog .end button', 'Copy here');
  };

  await send('Emulation.setFocusEmulationEnabled', { enabled: true }); // so that leaving a field counts
  for (const [width, height] of [[1180, 780], [860, 560], [390, 700]]) {
    await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: width < 500 });
    await load();
    const fits = () => run(`document.documentElement.scrollWidth <= innerWidth`);
    check((await text('h1')) === 'Home' && (await fits()), `${width}px: Home fits`);
    await place('Documents');
    check((await has('Lisbon trip')) && (await fits()), `${width}px: Documents fits`);
  }
  await send('Emulation.setDeviceMetricsOverride', { width: 1180, height: 780, deviceScaleFactor: 1, mobile: false });
  await load();
  await place('Documents');
  check((await text('.title p')).startsWith('11 items, 11.3 GB'), 'the folder adds up its items and size');
  check(await run(`${item('Lisbon trip')}.querySelectorAll('img').length === 2`), 'you can see into a folder');

  await choose('Lisbon trip'); await key(' '); await until(`document.querySelector('dialog').open`, 3000);
  check((await text('dialog')).includes('254 files') && (await text('dialog')).includes('lisbon-day-1.mp4'), 'Look inside counts the files and names the biggest');
  await run(`document.querySelector('dialog').close()`);

  await choose('budget.xlsx'); await key('F2'); await wait(200);
  await run(`(() => { const f = document.querySelector('.name-in'); f.value = 'plan.xlsx'; f.blur(); })()`);
  await until(`!!${item('plan.xlsx')}`, 3000); check(!(await has('budget.xlsx')), 'a file can be renamed');
  await key('z', { ctrlKey: true }); await until(`!!${item('budget.xlsx')}`, 3000); check(!(await has('plan.xlsx')), 'and the rename undone');

  await choose('budget.xlsx'); await key('Delete'); await toast('Moved budget.xlsx to the Recycle Bin');
  await until(`!${item('budget.xlsx')}`, 3000); check(true, 'a file can be deleted');
  await press('.toast button', 'Undo'); await until(`!!${item('budget.xlsx')}`, 3000); check(true, 'and put back');

  await choose('Harbour rebrand'); await copyToArchive();
  await until(`!!document.querySelector('.meter')`, 4000); check(true, 'a big copy shows how far it has got');
  await toast('Try again'); check((await text('#tray')).includes('open in Photoshop'), 'an open file is listed, and the rest carries on');
  await press('.job button', 'Try again'); await toast('Copied edit-v3.psd'); check(true, 'trying again finishes the job');
  await copyToArchive();
  await until(`document.querySelector('dialog').innerText.includes('already there')`, 3000); check(true, 'a name that is taken asks what to do');
  await press('dialog button', 'Cancel');

  await run(`(() => { const f = document.querySelector('#find'); f.focus(); f.value = 'lisbon'; f.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await until(`document.querySelector('#found')?.innerText.includes('258 matches')`, 4000); check(await has('Lisbon trip'), 'finding by name works');
  await press('.bt', 'Videos'); await until(`document.querySelector('#found')?.innerText.startsWith('7 matches')`, 3000); check(true, 'and can be narrowed to videos');
  await run(`document.querySelector('#find').focus()`); await key('Escape'); await wait(300);

  await run(`document.querySelector('[aria-label="Side by side"]').click()`);
  await until(`document.querySelectorAll('.pane').length === 2`, 3000); check(true, 'two folders sit side by side');
};
