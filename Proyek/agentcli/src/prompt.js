/**
 * Prompt sistem bersama untuk REPL, headless, dan TUI.
 *
 * Sebelumnya SYSTEM didefinisikan dobel di repl.js dan tui.jsx (dan salinan TUI
 * sempat terpotong saat refactor). Satu sumber kebenaran di file ini mencegah
 * divergensi perilaku antar mode.
 *
 * Project context: seperti GEMINI.md milik Gemini CLI, project bisa menaruh
 * aturan/konteks di AGENTS.md (standar repositori ini) atau CLAUDE.md/GEMINI.md
 * (kompatibilitas alat lain). File pertama yang ditemukan dimuat ke system
 * prompt dengan batas ukuran agar konteks model tetap aman.
 */
import { readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { discoverSkills } from './skills.js';

/** Batas ukuran project context yang dimuat (byte) — cukup untuk aturan operasional. */
const MAX_CONTEXT_BYTES = 12 * 1024;

/** Kandidat nama file konteks proyek, berurutan prioritas. */
const CONTEXT_FILES = ['AGENTS.md', 'CLAUDE.md', 'GEMINI.md'];

/** Prompt dasar: perilaku akar agent, sama di semua antarmuka. */
export const SYSTEM = `You are a CLI coding agent working in the user's project directory.
Be terse and concrete. Use tools to read files, list directories, and run commands
instead of guessing. Prefer the smallest correct change. After edits, summarize what
you changed and why. Never invent file contents — read before editing.`;

/**
 * Muat project context (AGENTS.md dsb) dari cwd.
 *
 * @param {string} cwd - direktori kerja
 * @returns {string} konten file konteks pertama yang ditemukan, atau '' kalau tidak ada
 */
export function loadProjectContext(cwd) {
  for (const name of CONTEXT_FILES) {
    const p = path.join(cwd, name);
    try {
      if (statSync(p).size > MAX_CONTEXT_BYTES) {
        // Terlalu besar: baca potongan awal saja, jangan buang seluruh file —
        // bagian atas biasanya berisi aturan terpenting.
        return readFileSync(p, 'utf8').slice(0, MAX_CONTEXT_BYTES) + '\n[... truncated]';
      }
      return readFileSync(p, 'utf8');
    } catch {
      // tidak ada / tidak terbaca → coba kandidat berikutnya
    }
  }
  return '';
}

/**
 * Susun system prompt final: prompt dasar + project context (kalau ada)
 * + katalog skill (nama + deskripsi saja; isi penuh lewat tool `skill`).
 *
 * @param {string} cwd - direktori kerja
 * @returns {string} system prompt siap kirim ke model
 */
export function buildSystem(cwd) {
  let prompt = SYSTEM;
  const ctx = loadProjectContext(cwd);
  if (ctx) prompt += `\n\nProject context (AGENTS.md/CLAUDE.md/GEMINI.md), follow it when relevant:\n${ctx}`;

  const skills = discoverSkills(cwd);
  if (skills.length) {
    const catalog = skills
      .map((s) => `- ${s.name}: ${s.description.slice(0, 200)}`)
      .join('\n');
    prompt += `\n\nAvailable skills — load one with the skill tool before using it:\n${catalog}`;
  }
  return prompt;
}
