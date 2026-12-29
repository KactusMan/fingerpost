// Makes the website's and README's pictures from the demo, in light and dark. Run through drive.mjs with headless
// Chrome while tools/serve.mjs is running: node tools/drive.mjs . tools/shots.mjs, then build the site again.
const BASE = process.env.SITE_URL ?? 'http://localhost:4823';
export default async ({ run, until, send, wait }) => {
  const { writeFileSync } = await import('node:fs');
  const size = (width, height, scale) => send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: scale, mobile: false });
  const save = async (name, clip) => {
    const photo = name.startsWith('img/') && name !== 'img/share';
    const { result } = await send('Page.captureScreenshot', { ...(photo ? { format: 'webp', quality: 88 } : { format: 'png' }), ...(clip && { clip: { ...clip, scale: 1 } }) });
    writeFileSync(new URL(`../site/${name}.${photo ? 'webp' : 'png'}`, import.meta.url), Buffer.from(result.data, 'base64'));
  };
  const go = async (path) => {
    if (!(await run(`!!document.querySelector('.crumbs').edit`))) { await run(`document.querySelectorAll('.place')[1].click()`); await until(`!!document.querySelector('.crumbs').edit`, 5000); }
    await run(`document.querySelector('.crumbs').edit()`); await wait(150);
    await run(`(() => { const f = document.querySelector('.crumbs input'); f.value = ${JSON.stringify(path)}; f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); })()`);
    await until(`document.querySelector('h1').textContent === ${JSON.stringify(path.split('\\').pop())}`, 5000);
  };
  const open = async (width, height, scale, listAs) => {
    await size(width, height, scale);
    await send('Page.navigate', { url: `${BASE}/app/` });
    await until(`document.querySelectorAll('.drives .seg i').length > 6`, 8000);
    await run(`localStorage.setItem('listAs', '${listAs}')`);
    await send('Page.navigate', { url: `${BASE}/app/` });
    await until(`document.querySelectorAll('.drives .seg i').length > 6`, 8000);
    await wait(500);
  };
  const press = (selector, text) => run(`[...document.querySelectorAll('${selector}')].find((b) => b.textContent.includes(${JSON.stringify(text)})).click()`);
  for (const scheme of ['light', 'dark']) {
    await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: scheme }] });
    await open(1180, 750, 2, 'pictures');
    await go('C:\\Users\\Sam\\Documents'); await wait(1500); await save(`img/documents-${scheme}`);

    await run(`document.querySelector('[aria-label="Lisbon trip"]').click()`); await wait(200);
    await press('.dock button', 'Look inside'); await wait(1200);
    await save(`img/inside-${scheme}`, await run(`(() => { const a = document.querySelector('dialog').getBoundingClientRect(); return { x: a.x + 7, y: a.y + 7, width: a.width - 14, height: a.height - 14 }; })()`));

    // The size column, in a folder with a note on it.
    await open(1100, 900, 2, 'list');
    await go('C:\\Users\\Sam\\AppData\\Local'); await run(`document.querySelectorAll('.cap button')[1].click()`); await wait(900);
    const list = await run(`(() => { const a = document.querySelector('.cap').getBoundingClientRect(); return { x: a.x - 8, y: a.y - 4 }; })()`);
    await save(`img/sizes-${scheme}`, { ...list, width: 820, height: 556 });

    // The end of a copy in which one file was open somewhere else.
    await open(1180, 750, 2, 'pictures');
    await go('C:\\Users\\Sam\\Documents'); await wait(500);
    await run(`document.querySelector('[aria-label="Harbour rebrand"]').click()`); await wait(200);
    await press('.dock button', 'Copy to'); await wait(300);
    await press('dialog .place', 'Media'); await wait(300);
    await press('dialog .place', 'Archive'); await wait(300);
    await press('dialog .end button', 'Copy here');
    await until(`!!document.querySelector('.job') && document.querySelector('.job').textContent.includes('Try again')`, 20000); await wait(600);
    await run(`document.querySelector('.toast')?.remove(); document.querySelector('[aria-label="Harbour rebrand"]').dispatchEvent(new MouseEvent('click', { bubbles: true, ctrlKey: true }))`); await wait(400);
    const card = await run(`(() => { const a = document.querySelector('.job').getBoundingClientRect(); return { x: a.x + a.width / 2 - 280, y: a.y + a.height / 2 - 140, width: 560, height: 280 }; })()`);
    card.x = Math.min(card.x, 1180 - 560); card.y = Math.min(card.y, 750 - 280);
    await save(`img/stuck-${scheme}`, card);
  }
  await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }] });
  await send('Page.navigate', { url: BASE }); await size(1200, 630, 1); await wait(900);
  await run(`document.documentElement.style.overflow = 'hidden'; document.querySelector('.bar nav').remove(); document.querySelector('.go').remove(); document.querySelector('.hero').style.paddingTop = '12px'; document.querySelector('.shelf').style.marginTop = '28px'`);
  await wait(900); await save('img/share');
  await size(512, 512, 1); await send('Page.navigate', { url: `${BASE}/mark.svg` }); await wait(400);
  await send('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } }); await save('mark');
  await send('Emulation.setDefaultBackgroundColorOverride', {});
};
