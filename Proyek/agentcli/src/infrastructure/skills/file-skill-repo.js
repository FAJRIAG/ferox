/**
 * Infrastructure Skills Repository — pemindaian `SKILL.md` dari proyek, global, dan bawaan paket.
 *
 * Prioritas (nama sama → sumber pertama menang):
 *   1. <cwd>/skills/<nama>/SKILL.md
 *   2. <cwd>/.agentcli/skills/<nama>/SKILL.md
 *   3. ~/.config/agentcli/skills/<nama>/SKILL.md
 *   4. <paket agentcli>/skills/<nama>/SKILL.md
 */
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { configDir, packageRoot } from '../config/paths.js';
import { parseFrontmatter } from '../../domain/skill/skill.js';

const BUNDLED_SKILLS = path.join(packageRoot(import.meta.url), 'skills');

export function discoverSkills(cwd) {
  const roots = [
    path.join(cwd, 'skills'),
    path.join(cwd, '.agentcli', 'skills'),
    path.join(configDir(), 'skills'),
    BUNDLED_SKILLS,
  ];
  const seen = new Set();
  const skills = [];
  for (const root of roots) {
    let entries;
    try {
      entries = readdirSync(root, { withFileTypes: true });
    } catch { continue; }
    for (const e of entries) {
      if (!e.isDirectory()) continue;
      const file = path.join(root, e.name, 'SKILL.md');
      let text;
      try {
        text = readFileSync(file, 'utf8');
      } catch { continue; }
      const { meta, body } = parseFrontmatter(text);
      const name = meta.name || e.name;
      if (seen.has(name)) continue;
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

export function loadSkill(cwd, name) {
  return discoverSkills(cwd).find((s) => s.name === name)?.body ?? null;
}
