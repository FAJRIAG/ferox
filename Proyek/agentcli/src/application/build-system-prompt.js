/**
 * Application Use Case — menyusun system prompt final dari prompt dasar +
 * project context + katalog skill (nama & deskripsi saja; isi dimuat on-demand).
 *
 * Menerima adapter `loadProjectContext` & `discoverSkills` via Dependency Injection.
 */
import { formatSkillCatalog } from '../domain/skill/skill.js';

export const SYSTEM = `You are a CLI coding agent working in the user's project directory.
Be terse and concrete. Use tools to read files, list directories, and run commands
instead of guessing. Prefer the smallest correct change. After edits, summarize what
you changed and why. Never invent file contents — read before editing.`;

/**
 * Susun system prompt lengkap untuk satu direktori kerja.
 *
 * @param {string} cwd
 * @param {{loadProjectContext?: (cwd: string) => string, discoverSkills?: (cwd: string) => Array<object>}} [deps]
 * @returns {string}
 */
export function buildSystem(cwd, { loadProjectContext, discoverSkills } = {}) {
  let prompt = SYSTEM;
  const ctx = loadProjectContext ? loadProjectContext(cwd) : '';
  if (ctx) {
    prompt += `\n\nProject context (AGENTS.md/CLAUDE.md/GEMINI.md), follow it when relevant:\n${ctx}`;
  }

  const skills = discoverSkills ? discoverSkills(cwd) : [];
  const catalog = formatSkillCatalog(skills);
  if (catalog) {
    prompt += `\n\nAvailable skills — load one with the skill tool before using it:\n${catalog}`;
  }
  return prompt;
}
