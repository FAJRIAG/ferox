/**
 * Domain Policy — parser HTML murni untuk ekstraksi teks web & hasil pencarian DuckDuckGo.
 */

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

/** Konversi HTML mentah menjadi teks polos ringkas yang ramah konteks LLM. */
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

/** Ekstrak hasil pencarian dari HTML lite DuckDuckGo (termasuk unwrap redirect `uddg`). */
export function parseDuckDuckGoHtml(html, maxResults = 5) {
  const results = [];
  const linkRe = /<a\b[^>]*class="[^"]*result__a[^"]*"[^>]*href="([^"]+)"[^>]*>([\s\S]*?)<\/a>/gi;
  const snippetRe = /<(?:a|div)\b[^>]*class="[^"]*result__snippet[^"]*"[^>]*>([\s\S]*?)<\/(?:a|div)>/gi;

  const links = [];
  let m;
  while ((m = linkRe.exec(html)) !== null) {
    let href = decodeHtmlEntities(m[1]);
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
