/**
 * Domain Skill — parser frontmatter minimal & katalog ringkas Agent Skills.
 */

/**
 * Pisahkan frontmatter (`--- ... ---`) dari isi markdown.
 * Parser sengaja minimal: satu baris `key: value`, tanpa dependency YAML penuh.
 *
 * @param {string} text
 * @returns {{meta: Record<string, string>, body: string}}
 */
export function parseFrontmatter(text) {
  const m = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?/.exec(text);
  if (!m) return { meta: {}, body: text };
  const meta = {};
  for (const line of m[1].split(/\r?\n/)) {
    const i = line.indexOf(':');
    if (i < 0) continue;
    const k = line.slice(0, i).trim();
    if (!k) continue;
    meta[k] = line.slice(i + 1).trim().replace(/^["']|["']$/g, '');
  }
  return { meta, body: text.slice(m[0].length) };
}

/**
 * Susun teks katalog skill untuk disisipkan ke system prompt (nama + deskripsi saja).
 *
 * @param {Array<{name: string, description: string}>} skills
 * @returns {string}
 */
export function formatSkillCatalog(skills) {
  if (!skills?.length) return '';
  return skills
    .map((s) => `- ${s.name}: ${String(s.description ?? '').slice(0, 200)}`)
    .join('\n');
}
