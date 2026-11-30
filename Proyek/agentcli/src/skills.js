/**
 * Skills — instruksi terspesialisasi yang dimuat on-demand (pola Agent Skills,
 * sama seperti pi/free-pi-cli: satu folder per skill berisi SKILL.md dengan
 * frontmatter YAML minimal `name` + `description`).
 *
 * Kenapa on-demand: deskripsi semua skill selalu masuk system prompt (murah,
 * daftar saja), tapi isi penuh baru dimuat lewat tool `skill` saat relevan —
 * konteks model tetap efisien walau ada banyak skill.
 *
 * Sumber (prioritas: proyek menimpa global, nama sama → yang pertama menang):
 *   1. <cwd>/skills/<nama>/SKILL.md
 *   2. <cwd>/.agentcli/skills/<nama>/SKILL.md
 *   3. ~/.config/agentcli/skills/<nama>/SKILL.md
 *   4. <paket agentcli>/skills/<nama>/SKILL.md   (skill bawaan)
 */
import { readdirSync, readFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/**
 * Akar skill bawaan paket (skills/ di samping package.json).
 * Dipakai sebagai fallback terakhir supaya skill contoh tetap tersedia walau
 * agentcli dijalankan dari direktori proyek lain.
 */
const BUNDLED_SKILLS = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', 'skills');

/**
 * Pisahkan frontmatter (--- ... ---) dari isi markdown.
 * Parser sengaja minimal: satu baris `key: value`, tanpa YAML penuh.
 *
 * @param {string} text - isi file SKILL.md
 * @returns {{meta: object, body: string}}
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
 * Temukan semua skill dari direktori proyek & global.
 *
 * @param {string} cwd - direktori kerja
 * @returns {Array<{name: string, description: string, body: string, source: string}>}
 */
export function discoverSkills(cwd) {
  const roots = [
    path.join(cwd, 'skills'),
    path.join(cwd, '.agentcli', 'skills'),
    path.join(os.homedir(), '.config', 'agentcli', 'skills'),
    BUNDLED_SKILLS,
  ];
  const seen = new Set();
  const skills = [];
  for (const root of roots) {
    let entries;
    try {
      entries = readdirSync(root, { withFileTypes: true });
    } catch { continue; } // direktori tidak ada: normal
    for (const e of entries) {
      if (!e.isDirectory()) continue;
      const file = path.join(root, e.name, 'SKILL.md');
      let text;
      try {
        text = readFileSync(file, 'utf8');
      } catch { continue; } // folder tanpa SKILL.md: abaikan
      const { meta, body } = parseFrontmatter(text);
      const name = meta.name || e.name;
      if (seen.has(name)) continue; // proyek menimpa global
      seen.add(name);
      skills.push({
        name,
        description: meta.description || '(tanpa deskripsi)',
        body,
        source: path.dirname(file),
      });
    }
  }
  return skills;
}

/**
 * Muat isi skill berdasarkan nama.
 *
 * @param {string} cwd  - direktori kerja
 * @param {string} name - nama skill (frontmatter atau nama folder)
 * @returns {string|null} isi skill tanpa frontmatter, atau null kalau tidak ada
 */
export function loadSkill(cwd, name) {
  return discoverSkills(cwd).find((s) => s.name === name)?.body ?? null;
}
