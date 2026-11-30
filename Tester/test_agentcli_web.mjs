/**
 * Test Slice 5: Tool web (`web_fetch`, `web_search`) + guard SSRF & parsing HTML/JSON.
 */
import assert from 'node:assert/strict';
import http from 'node:http';

const { validateUrl, isPrivateHost } = await import('../Proyek/agentcli/src/domain/policy/security.js');
const { htmlToText, parseDuckDuckGoHtml } = await import('../Proyek/agentcli/src/domain/policy/html.js');
const { webFetch, webSearch } = await import('../Proyek/agentcli/src/infrastructure/tools/web-client.js');
const { TOOL_DEFS } = await import('../Proyek/agentcli/src/application/tool-registry.js');
const { executeTool } = await import('../Proyek/agentcli/src/interfaces/cli/container.js');

// 1. TOOL_DEFS memuat web_fetch & web_search
assert.ok(TOOL_DEFS.some((t) => t.function.name === 'web_fetch'));
assert.ok(TOOL_DEFS.some((t) => t.function.name === 'web_search'));

// 2. SSRF & protocol guard
for (const bad of [
  'file:///etc/passwd',
  'ftp://example.com/a',
  'http://localhost:3000/',
  'http://127.0.0.1/admin',
  'http://169.254.169.254/latest/meta-data/',
  'http://10.0.0.1/',
  'http://192.168.1.1/',
  'http://172.16.0.5/',
  'http://[::1]/',
  'http://2130706433/',
]) {
  assert.throws(() => validateUrl(bad), `harus menolak ${bad}`);
}
assert.equal(isPrivateHost('example.com'), false);
assert.equal(validateUrl('https://example.com/docs').hostname, 'example.com');

// 3. htmlToText & entity decoding
const parsedHtml = htmlToText(`<!doctype html>
<html>
<head><title>Judul &amp; Demo</title><style>.x{color:red}</style></head>
<body>
  <script>alert("xss")</script>
  <h1>Halo &lt;Dunia&gt;</h1>
  <p>Baris pertama &#39;ok&#39;.</p>
  <ul><li>Item 1</li><li>Item 2</li></ul>
</body>
</html>`);
assert.equal(parsedHtml.title, 'Judul & Demo');
assert.doesNotMatch(parsedHtml.text, /alert\(/);
assert.doesNotMatch(parsedHtml.text, /color:red/);
assert.match(parsedHtml.text, /Halo <Dunia>/);
assert.match(parsedHtml.text, /Baris pertama 'ok'\./);
assert.match(parsedHtml.text, /- Item 1/);

// 4. DuckDuckGo HTML parser + unwrap uddg
const ddgSample = `
<div class="result">
  <a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fnodejs.org%2Fen&amp;rut=1">Node.js &amp; Docs</a>
  <a class="result__snippet">JavaScript runtime built on V8.</a>
</div>
<div class="result">
  <a class="result__a" href="https://example.org/guide">Example Guide</a>
  <div class="result__snippet">Panduan <b>ringkas</b>.</div>
</div>`;
const ddgItems = parseDuckDuckGoHtml(ddgSample, 5);
assert.equal(ddgItems.length, 2);
assert.equal(ddgItems[0].url, 'https://nodejs.org/en');
assert.equal(ddgItems[0].title, 'Node.js & Docs');
assert.equal(ddgItems[0].snippet, 'JavaScript runtime built on V8.');
assert.equal(ddgItems[1].snippet, 'Panduan ringkas.');

// 5. Integration dengan local HTTP stub server
const server = http.createServer((req, res) => {
  if (req.url === '/page') {
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    res.end('<html><head><title>Stub Page</title></head><body><p>Konten utama!</p></body></html>');
    return;
  }
  if (req.url === '/data.json') {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ ok: true, count: 7 }));
    return;
  }
  if (req.url === '/bin.png') {
    res.writeHead(200, { 'content-type': 'image/png' });
    res.end(Buffer.from([137, 80, 78, 71]));
    return;
  }
  if (req.url === '/redir') {
    res.writeHead(302, { location: '/page' });
    res.end();
    return;
  }
  if (req.url.startsWith('/search-json')) {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({
      results: [
        { title: 'Hasil JSON 1', url: 'https://a.example/', content: 'Ringkasan A' },
        { title: 'Hasil JSON 2', url: 'https://b.example/', content: 'Ringkasan B' },
      ],
    }));
    return;
  }
  if (req.url.startsWith('/search-ddg')) {
    res.writeHead(200, { 'content-type': 'text/html' });
    res.end(ddgSample);
    return;
  }
  res.writeHead(404);
  res.end('missing');
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const port = server.address().port;

try {
  // Default tanpa allowPrivate harus memblokir 127.0.0.1
  await assert.rejects(() => executeTool('web_fetch', { url: `http://127.0.0.1:${port}/page` }, { cwd: process.cwd(), confirm: async () => true }));

  // Dengan allowPrivateWeb=true: HTML + redirect + JSON + binary guard
  const htmlOut = await executeTool('web_fetch', { url: `http://127.0.0.1:${port}/redir` }, {
    cwd: process.cwd(), confirm: async () => true, allowPrivateWeb: true,
  });
  assert.match(htmlOut, /Title: Stub Page/);
  assert.match(htmlOut, /Konten utama!/);

  const jsonOut = await webFetch(`http://127.0.0.1:${port}/data.json`, { allowPrivate: true });
  assert.match(jsonOut, /"count":7/);

  const binOut = await webFetch(`http://127.0.0.1:${port}/bin.png`, { allowPrivate: true });
  assert.match(binOut, /Unsupported binary content-type/);

  // web_search via JSON endpoint & HTML endpoint
  const sJson = await webSearch('agentcli', {
    searchURL: `http://127.0.0.1:${port}/search-json?q={query}`,
    allowPrivate: true,
  });
  assert.match(sJson, /1\. Hasil JSON 1/);
  assert.match(sJson, /https:\/\/b\.example\//);

  process.env.AGENTCLI_SEARCH_URL = `http://127.0.0.1:${port}/search-ddg`;
  const sHtml = await executeTool('web_search', { query: 'nodejs', max_results: 1 }, {
    cwd: process.cwd(), confirm: async () => true, allowPrivateWeb: true,
  });
  delete process.env.AGENTCLI_SEARCH_URL;
  assert.match(sHtml, /1\. Node\.js & Docs/);
  assert.doesNotMatch(sHtml, /2\. Example Guide/, 'max_results=1 harus membatasi hasil');

  console.log('PASS test_agentcli_web');
} finally {
  server.close();
}
