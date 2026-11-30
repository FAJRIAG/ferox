/**
 * Infrastructure FS Tools — adapter operasi filesystem untuk tool bawaan
 * (`read_file`, `write_file`, `edit_file`, `list_dir`, `glob`, `grep`).
 */
import { mkdirSync, readFileSync, writeFileSync, statSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { diffText } from '../../domain/policy/diff.js';
import { globToRegex } from '../../domain/policy/glob.js';

const SKIP_DIRS = new Set(['node_modules', '.git']);

function walkFiles(root, maxFiles = 5000) {
  const out = [];
  const visit = (dir, rel) => {
    if (out.length >= maxFiles) return;
    let entries;
    try {
      entries = readdirSync(dir, { withFileTypes: true });
    } catch { return; }
    for (const e of entries) {
      if (out.length >= maxFiles) return;
      const child = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) {
        if (!SKIP_DIRS.has(e.name) && !e.name.startsWith('.')) visit(path.join(dir, e.name), child);
      } else if (e.isFile()) {
        out.push(child);
      }
    }
  };
  visit(root, '');
  return out;
}

export function readFileTool(args, { cwd }) {
  if (typeof args.path !== 'string' || !args.path.trim()) return 'ERROR: path is required';
  const p = path.resolve(cwd, args.path);
  const stat = statSync(p);
  if (stat.isDirectory()) return `ERROR: "${args.path}" is a directory, use list_dir instead`;
  if (stat.size > 256 * 1024) return `[file too large: ${stat.size} bytes]`;
  return readFileSync(p, 'utf8');
}

export async function writeFileTool(args, { cwd, confirm, onBeforeWrite }) {
  if (typeof args.path !== 'string' || !args.path.trim()) return 'ERROR: path is required';
  if (typeof args.content !== 'string') return 'ERROR: content must be a string';
  const p = path.resolve(cwd, args.path);
  let old = null;
  try { old = readFileSync(p, 'utf8'); } catch { /* file baru */ }
  if (old !== null && old === args.content) return `unchanged ${args.path} (content identical)`;
  if (old !== null) {
    const diff = diffText(old, args.content)
      ?? `(${old.split('\n').length} → ${args.content.split('\n').length} lines, too large for diff preview)`;
    if (!(await confirm(`Overwrite ${args.path}?\n${diff}`))) return 'CANCELLED by user';
  }
  onBeforeWrite?.(p);
  mkdirSync(path.dirname(p), { recursive: true });
  writeFileSync(p, args.content);
  return `wrote ${args.path} (${args.content.length} bytes)`;
}

export async function editFileTool(args, { cwd, confirm, onBeforeWrite }) {
  if (typeof args.path !== 'string' || !args.path.trim()) return 'ERROR: path is required';
  if (typeof args.old_string !== 'string' || !args.old_string) return 'ERROR: old_string must be a non-empty string';
  if (typeof args.new_string !== 'string') return 'ERROR: new_string must be a string';
  const p = path.resolve(cwd, args.path);
  const src = readFileSync(p, 'utf8');
  const count = src.split(args.old_string).length - 1;
  if (count === 0) {
    return `ERROR: old_string not found in ${args.path}. Read the file again and copy the text exactly, including whitespace.`;
  }
  if (count > 1 && !args.replace_all) {
    return `ERROR: old_string occurs ${count} times in ${args.path}. Add surrounding context to make it unique, or set replace_all=true.`;
  }
  // Pakai callback `() => args.new_string` agar karakter khusus `$&`, `$$`, `$1` tidak dikorupsi oleh String.replace.
  const next = args.replace_all && count > 1
    ? src.replaceAll(args.old_string, () => args.new_string)
    : src.replace(args.old_string, () => args.new_string);
  const diff = diffText(src, next)
    ?? `(${src.split('\n').length} → ${next.split('\n').length} lines, too large for diff preview)`;
  if (!(await confirm(`Edit ${args.path}?\n${diff}`))) return 'CANCELLED by user';
  onBeforeWrite?.(p);
  writeFileSync(p, next);
  return `edited ${args.path} (${count} occurrence${count > 1 ? 's' : ''} replaced)`;
}

export function listDirTool(args, { cwd }) {
  const p = path.resolve(cwd, args.path || '.');
  const entries = readdirSync(p, { withFileTypes: true });
  return entries
    .slice(0, 200)
    .map((e) => `${e.isDirectory() ? 'd' : '-'} ${e.name}`)
    .join('\n') || '(empty)';
}

export function globTool(args, { cwd }) {
  if (typeof args.pattern !== 'string' || !args.pattern.trim()) return 'ERROR: pattern is required';
  const base = path.resolve(cwd, args.path ?? '.');
  const pat = args.pattern.replace(/^\.\//, '');
  const re = globToRegex(pat);
  const hits = walkFiles(base).filter((f) => re.test(f));
  if (!hits.length) return '(no matches)';
  const shown = hits.slice(0, 200);
  return shown.join('\n') + (hits.length > shown.length ? `\n(...${hits.length - shown.length} more)` : '');
}

export function grepTool(args, { cwd }) {
  if (typeof args.pattern !== 'string' || !args.pattern) return 'ERROR: pattern is required';
  const target = path.resolve(cwd, args.path ?? '.');
  const re = new RegExp(args.pattern);
  const stat = statSync(target);
  const isSingleFile = stat.isFile();
  const files = isSingleFile ? [path.relative(cwd, target) || path.basename(target)] : walkFiles(target);
  const nameRe = args.include ? globToRegex(args.include) : null;
  const lines = [];
  for (const f of files) {
    if (nameRe && !nameRe.test(path.basename(f))) continue;
    let content;
    try {
      content = readFileSync(isSingleFile ? target : path.resolve(target, f), 'utf8');
    } catch { continue; }
    const arr = content.split('\n');
    for (let i = 0; i < arr.length && lines.length < 200; i++) {
      if (re.test(arr[i])) lines.push(`${f}:${i + 1}: ${arr[i].slice(0, 200)}`);
    }
    if (lines.length >= 200) break;
  }
  return lines.join('\n') || '(no matches)';
}
