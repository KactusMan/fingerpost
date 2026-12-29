import assert from 'node:assert/strict';
import test from 'node:test';
import middleware, { wantsMarkdown } from '../middleware.js';

test('Markdown goes only to clients that ask for it at least as much as HTML', () => {
  for (const [accept, expected] of [
    ['text/markdown', true],
    ['text/markdown, text/html;q=0.8', true],
    ['text/markdown, text/html, */*;q=0.1', true],
    ['text/html, text/markdown;q=0.5', false],
    ['text/markdown;q=0', false],
    ['text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8', false],
    ['*/*', false],
    ['', false],
  ]) assert.equal(wantsMarkdown(accept), expected, accept);
});

const ask = (path, accept) => middleware(new Request(`https://x.test${path}`, { headers: { accept } }));

test('pages are rewritten and everything else passes through', async () => {
  assert.match((await ask('/', 'text/markdown')).headers.get('x-middleware-rewrite'), /\/index\.md$/);
  assert.match((await ask('/about/', 'text/markdown')).headers.get('x-middleware-rewrite'), /\/about\.md$/);
  assert.equal((await ask('/', 'text/html')).headers.get('x-middleware-next'), '1');
  assert.equal((await ask('/llms.txt', 'text/markdown')).headers.get('x-middleware-next'), '1');
});

test('a missing page is a 404 in Markdown too', async (t) => {
  t.mock.method(globalThis, 'fetch', async () => new Response('# Page not found'));
  const answer = await ask('/nothing-here', 'text/markdown');
  assert.equal(answer.status, 404);
  assert.match(answer.headers.get('content-type'), /^text\/markdown/);
  assert.equal(answer.headers.get('vary'), 'Accept');
  assert.equal(await answer.text(), '# Page not found');
});
