/**
 * Infrastructure Project Context — membaca AGENTS.md / CLAUDE.md / GEMINI.md di cwd.
 */
import { readFileSync, statSync } from 'node:fs';
import path from 'node:path';

const MAX_CONTEXT_BYTES = 12 * 1024;
const CONTEXT_FILES = ['AGENTS.md', 'CLAUDE.md', 'GEMINI.md'];

export function loadProjectContext(cwd) {
  for (const name of CONTEXT_FILES) {
    const p = path.join(cwd, name);
    try {
      if (statSync(p).size > MAX_CONTEXT_BYTES) {
        return readFileSync(p, 'utf8').slice(0, MAX_CONTEXT_BYTES) + '\n[... truncated]';
      }
      return readFileSync(p, 'utf8');
    } catch { /* kandidat berikutnya */ }
  }
  return '';
}
