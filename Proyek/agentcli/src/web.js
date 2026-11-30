/**
 * Tool web zero-dependency (`web_fetch`, `web_search`) berbasis fetch bawaan Node.
 *
 * Keamanan dasar:
 *   - Hanya protokol http/https (menolak file://, ftp://, dll.)
 *   - Proteksi SSRF: memblokir host loopback/private/link-local termasuk setelah
 *     redirect HTTP (kecuali `allowPrivate: true` untuk harness test lokal).
 *   - Batas timeout & ukuran konten agar konteks model tidak dibanjiri halaman raksasa.
 */

const USER_AGENT = 'agentcli/0.1 (+https://github.com/agentcli)';
const MAX_REDIRECTS = 5;

const NAMED_ENTITIES = {
  amp: '&',
  lt: '<',
  gt: '>',
  quot: '"',
  apos: "'",
  nbsp: ' ',
};

/** Decode entitas HTML umum & numerik. */
export function decodeHtmlEntities(s) {
  return String(s ?? '').replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (m, code) => {
    const lc = code.toLowerCase();
    if (lc in NAMED_ENTITIES) return NAMED_ENTITIES[lc];
    if (lc.startsWith('#x')) {
      const cp = Number.parseInt(lc.slice(2), 16);
      return Number.isFinite(cp) ? String.fromCodePoint(cp) : m;
    }
    if (lc.startsWith('#')) {
      const cp = Number.parseInt(lc.slice(1), 10);
      return Number.isFinite(cp) ? String.fromCodePoint(cp) : m;
    }
    return m;
  });
}

/**
 * Cek apakah hostname mengarah ke loopback, jaringan privat RFC1918, atau link-local.
 *
 * @param {string} hostname
 * @returns {boolean}
 */
export function isPrivateHost(hostname) {
  const h = String(hostname ?? '').toLowerCase().replace(/^\[|\]$/g, '');
  if (!h) return true;
  if (h === 'localhost' || h.endsWith('.localhost') || h.endsWith('.local') || h === '0.0.0.0') return true;
  // IPv6 loopback / link-local / unique-local / IPv4-mapped
  if (h === '::1' || h === '::' || h.startsWith('fe80:') || h.startsWith('fc') || h.startsWith('fd') || h.startsWith('::ffff:')) {
    return true;
  }
  // Bare numeric IPv4 (mis. 2130706433) atau hex (0x7f000001)
  if (/^(0x[0-9a-f]+|\d+)$/i.test(h)) return true;
  // IPv4 standar
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(h);
  if (m) {
    const [a, b] = [Number(m[1]), Number(m[2])];
    if (a === 0 || a === 10 || a === 127) return true;
    if (a === 169 && b === 254) return true;
    if (a === 192 && b === 168) return true;
    if (a === 172 && b >= 16 && b <= 31) return true;
    if (a === 100 && b >= 64 && b <= 127) return true; // CGNAT
  }
  return false;
}

/**
 * Validasi URL (protokol + guard SSRF).
 *
 * @param {string} rawUrl
 * @param {object} [opts]
 * @param {boolean} [opts.allowPrivate=false]
 * @returns {URL}
 */
export function validateUrl(rawUrl, { allowPrivate = false } = {}) {
  let u;
  try {
    u = new URL(String(rawUrl ?? '').trim());
  } catch {
    throw new Error(`Invalid URL: ${rawUrl}`);
  }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') {
    throw new Error(`Unsupported URL protocol: ${u.protocol} (only http/https allowed)`);
  }
  if (!allowPrivate && isPrivateHost(u.hostname)) {
    throw new Error(`Blocked private/loopback host: ${u.hostname}`);
  }
  return u;
}

/**
 * Konversi HTML mentah menjadi teks polos ringkas yang ramah konteks LLM.
 *
 * @param {string} html
 * @returns {{title: string, text: string}}
 */
export function htmlToText(html) {
  const src = String(html ?? '');
  const titleMatch = /<title[^>]*>([\s\S]*?)<\/title>/i.exec(src);
  const title = titleMatch ? decodeHtmlEntities(titleMatch[1].replace(/\s+/g, ' ').trim()) : '';

  const stripped = src
    .replace(/<!--[\s\S]*?-->/g, ' ')
    .replace(/<(script|style|noscript|svg|head)\b[^>]*>[\s\S]*?<\/\1>/gi, '\n')
    .replace(/<(br|hr)\s*\/?>/gi, '\n')
    .replace(/<\/(p|div|section|article|header|footer|nav|main|h[1-6]|li|tr|blockquote|pre)>/gi, '\n')
    .replace(/<li\b[^>]*>/gi, '- ')
    .replace(/<[^>]+>/g, ' ');

  const text = decodeHtmlEntities(stripped)
    .replace(/[ \t\f\v]+/g, ' ')
    .replace(/ *\n */g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();

  return { title, text };
}

/**
 * Fetch dengan validasi tiap hop redirect (anti SSRF via 302 ke IP internal).
 */
async function safeFetch(rawUrl, { timeoutMs = 15_000, allowPrivate = false, headers = {} } = {}) {
  let current = validateUrl(rawUrl, { allowPrivate });
  for (let hop = 0; hop <= MAX_REDIRECTS; hop++) {
    const res = await fetch(current.href, {
      redirect: 'manual',
      headers: { 'user-agent': USER_AGENT, ...headers },
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (res.status >= 300 && res.status < 400) {
      const loc = res.headers.get('location');
      if (!loc) return { res, finalUrl: current.href };
      current = validateUrl(new URL(loc, current).href, { allowPrivate });
      continue;
    }
    return { res, finalUrl: current.href };
  }
  throw new Error(`Too many redirects (>${MAX_REDIRECTS})`);
}

/**
 * Ambil isi sebuah halaman web atau dokumen teks/JSON.
 *
 * @param {string} url
 * @param {object} [opts]
 * @param {number} [opts.maxChars=20000]
 * @param {number} [opts.timeoutMs=15000]
 * @param {boolean} [opts.allowPrivate=false]
 * @returns {Promise<string>}
 */
export async function webFetch(url, { maxChars = 20_000, timeoutMs = 15_000, allowPrivate = false } = {}) {
  const { res, finalUrl } = await safeFetch(url, {
    timeoutMs,
    allowPrivate,
    headers: { accept: 'text/html, text/plain, application/json, application/xml;q=0.9, */*;q=0.1' },
  });
  if (!res.ok) {
    return `ERROR: HTTP ${res.status} ${res.statusText} (${finalUrl})`;
  }
  const ct = (res.headers.get('content-type') ?? '').toLowerCase();
  const isText = !ct || ct.startsWith('text/') || ct.includes('json') || ct.includes('xml') || ct.includes('javascript');
  if (!isText) {
    return `ERROR: Unsupported binary content-type "${ct}" at ${finalUrl}`;
  }

  const raw = await res.text();
  let title = '';
  let body = raw;
  if (ct.includes('html') || /^\s*<!doctype\s+html/i.test(raw) || /^\s*<html\b/i.test(raw)) {
    ({ title, text: body } = htmlToText(raw));
  }

  const clipped = body.length > maxChars
    ? body.slice(0, maxChars) + `\n[... truncated, ${body.length} total chars]`
    : body;

  const header = title ? `URL: ${finalUrl}\nTitle: ${title}\n\n` : `URL: ${finalUrl}\n\n`;
  return header + (clipped || '(empty body)');
}

/**
 * Ekstrak hasil pencarian dari halaman HTML lite DuckDuckGo.
 *
 * @param {string} html
 * @param {number} [maxResults=5]
 * @returns {Array<{title: string, url: string, snippet: string}>}
 */
export function parseDuckDuckGoHtml(html, maxResults = 5) {
  const results = [];
  const linkRe = /<a\b[^>]*class="[^"]*result__a[^"]*"[^>]*href="([^"]+)"[^>]*>([\s\S]*?)<\/a>/gi;
  const snippetRe = /<(?:a|div)\b[^>]*class="[^"]*result__snippet[^"]*"[^>]*>([\s\S]*?)<\/(?:a|div)>/gi;

  const links = [];
  let m;
  while ((m = linkRe.exec(html)) !== null) {
    let href = decodeHtmlEntities(m[1]);
    // DuckDuckGo membungkus URL target di parameter uddg
    try {
      const parsed = new URL(href, 'https://html.duckduckgo.com');
      const uddg = parsed.searchParams.get('uddg');
      if (uddg) href = uddg;
    } catch { /* biarkan href apa adanya */ }
    const title = decodeHtmlEntities(m[2].replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim());
    if (title && href) links.push({ title, url: href, pos: m.index });
  }

  const snippets = [];
  while ((m = snippetRe.exec(html)) !== null) {
    const snippet = decodeHtmlEntities(m[1].replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim());
    snippets.push({ snippet, pos: m.index });
  }

  for (let i = 0; i < links.length && results.length < maxResults; i++) {
    const nextPos = links[i + 1]?.pos ?? Number.POSITIVE_INFINITY;
    const matchSnip = snippets.find((s) => s.pos > links[i].pos && s.pos < nextPos);
    results.push({
      title: links[i].title,
      url: links[i].url,
      snippet: matchSnip?.snippet ?? '',
    });
  }
  return results;
}

/**
 * Cari informasi di web dan kembalikan daftar ringkas (judul + URL + cuplikan).
 *
 * Endpoint default: DuckDuckGo HTML lite (zero-API-key).
 * Bisa diganti lewat env `AGENTCLI_SEARCH_URL` (mis. instance SearXNG JSON
 * `https://searx.example/search?format=json&q={query}`).
 *
 * @param {string} query
 * @param {object} [opts]
 * @param {number} [opts.maxResults=5]
 * @param {number} [opts.timeoutMs=15000]
 * @param {string} [opts.searchURL]
 * @param {boolean} [opts.allowPrivate=false]
 * @returns {Promise<string>}
 */
export async function webSearch(query, {
  maxResults = 5,
  timeoutMs = 15_000,
  searchURL = process.env.AGENTCLI_SEARCH_URL,
  allowPrivate = false,
} = {}) {
  const q = String(query ?? '').trim();
  if (!q) return 'ERROR: query must not be empty';

  const cap = Math.max(1, Math.min(20, Number(maxResults) || 5));
  let target;
  if (searchURL) {
    target = searchURL.includes('{query}')
      ? searchURL.replace('{query}', encodeURIComponent(q))
      : `${searchURL}${searchURL.includes('?') ? '&' : '?'}q=${encodeURIComponent(q)}`;
  } else {
    target = `https://html.duckduckgo.com/html/?q=${encodeURIComponent(q)}`;
  }

  const { res } = await safeFetch(target, {
    timeoutMs,
    allowPrivate: allowPrivate || Boolean(searchURL && process.env.AGENTCLI_SEARCH_URL),
    headers: { accept: 'application/json, text/html;q=0.9' },
  });
  if (!res.ok) {
    return `ERROR: search HTTP ${res.status} ${res.statusText}`;
  }

  const ct = (res.headers.get('content-type') ?? '').toLowerCase();
  const body = await res.text();
  let items = [];

  if (ct.includes('json') || body.trim().startsWith('{') || body.trim().startsWith('[')) {
    try {
      const data = JSON.parse(body);
      const arr = Array.isArray(data) ? data : (data.results ?? data.items ?? []);
      items = arr.slice(0, cap).map((r) => ({
        title: String(r.title ?? r.name ?? '(tanpa judul)').trim(),
        url: String(r.url ?? r.link ?? '').trim(),
        snippet: String(r.content ?? r.snippet ?? r.description ?? '').trim(),
      })).filter((r) => r.url);
    } catch {
      items = parseDuckDuckGoHtml(body, cap);
    }
  } else {
    items = parseDuckDuckGoHtml(body, cap);
  }

  if (!items.length) return `(no search results for "${q}")`;
  return items.map((r, i) => {
    const lines = [`${i + 1}. ${r.title}`, `   ${r.url}`];
    if (r.snippet) lines.push(`   ${r.snippet}`);
    return lines.join('\n');
  }).join('\n\n');
}
