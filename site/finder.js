// Searches the demo's 100,000 made-up files away from the page, so that typing and scrolling stay smooth.
self.window = self;
const find = (text) => self.__TAURI__.core.invoke('find', { query: { text, limit: 6 } });
// A few searches nobody sees, so that the browser has got into its stride before the first one is timed.
const ready = import('/app/demo.js').then(async () => { for (const text of ['a', 'in', 'o e', 'final', 'x', '20']) await find(text); });
self.onmessage = async ({ data: { asked, text } }) => {
  await ready;
  const result = await find(text);
  postMessage({ asked, text, ...result, items: result.items.map((item) => ({ ...item, picture: self.__DEMO_THUMB__(item.id, 64) })) });
};
