/**
 * Infrastructure Web Client — HTTP fetch & pencarian web berbasis fetch bawaan Node,
 * memakai kebijakan validasi URL/SSRF & parser HTML dari `domain/policy`.
 */
import { validateUrl } from '../../domain/policy/security.js';
import { htmlToText, parseDuckDuckGoHtml } from '../../domain/policy/html.js';

const USER_AGENT = 'agentcli/0.1 (+https://github.com/agentcli)';
const MAX_REDIRECTS = 5;
const MAX_RAW_BYTES = 2 * 1024 * 1024;

/** Baca body teks dengan batas maksimum byte agar halaman raksasa tidak menghabiskan RAM. */
async function readTextLimited(res, maxBytes = MAX_RAW_BYTES) {
  if (!res.body) return '';
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let out = '';
  let seen = 0;
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      seen += value.byteLength;
      if (seen > maxBytes) {
        const keep = value.byteLength - (seen - maxBytes);
        if (keep > 0) out += decoder.decode(value.subarray(0, keep), { stream: true });
        await reader.cancel().catch(() => {});
        break;
      }
      out += decoder.decode(value, { stream: true });
    }
    out += decoder.decode();
    return out;
  } finally {
    reader.releaseLock();
  }
}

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
      await res.body?.cancel?.().catch(() => {});
      current = validateUrl(new URL(loc, current).href, { allowPrivate });
      continue;
    }
    return { res, finalUrl: current.href };
  }
  throw new Error(`Too many redirects (>${MAX_REDIRECTS})`);
}

export async function webFetch(url, { maxChars = 20_000, timeoutMs = 15_000, allowPrivate = false } = {}) {
  const { res, finalUrl } = await safeFetch(url, {
    timeoutMs,
    allowPrivate,
    headers: { accept: 'text/html, text/plain, application/json, application/xml;q=0.9, */*;q=0.1' },
  });
  if (!res.ok) {
    await res.body?.cancel?.().catch(() => {});
    return `ERROR: HTTP ${res.status} ${res.statusText} (${finalUrl})`;
  }
  const ct = (res.headers.get('content-type') ?? '').toLowerCase();
  const isText = !ct || ct.startsWith('text/') || ct.includes('json') || ct.includes('xml') || ct.includes('javascript');
  if (!isText) {
    await res.body?.cancel?.().catch(() => {});
    return `ERROR: Unsupported binary content-type "${ct}" at ${finalUrl}`;
  }

  const raw = await readTextLimited(res);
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
  if (!res.ok) return `ERROR: search HTTP ${res.status} ${res.statusText}`;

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
