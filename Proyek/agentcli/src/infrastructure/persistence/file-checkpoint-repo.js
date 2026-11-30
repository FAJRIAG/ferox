/**
 * Infrastructure Persistence — penyimpanan snapshot checkpoint file per sesi.
 *
 * Mengimplementasikan `CheckpointStorePort` dari `domain/ports.js`.
 */
import { mkdirSync, readFileSync, writeFileSync, statSync, unlinkSync, existsSync } from 'node:fs';
import path from 'node:path';
import { checkpointsDir } from '../config/paths.js';
import { validateSessionId } from '../../domain/conversation/session.js';

const MAX_CHECKPOINTS = 30;
const MAX_SNAPSHOT_BYTES = 512 * 1024;

export class CheckpointStore {
  constructor(sessionId) {
    this.items = [];
    this.draft = null;
    this.sessionId = null;
    this.reset(sessionId);
  }

  reset(sessionId) {
    this.sessionId = validateSessionId(sessionId);
    this.draft = null;
    this.items = this.#load();
  }

  #filePath() {
    return path.join(checkpointsDir(), `${this.sessionId}.json`);
  }

  #load() {
    try {
      const data = JSON.parse(readFileSync(this.#filePath(), 'utf8'));
      return Array.isArray(data) ? data : [];
    } catch {
      return [];
    }
  }

  #save() {
    try {
      mkdirSync(checkpointsDir(), { recursive: true });
      writeFileSync(this.#filePath(), JSON.stringify(this.items));
    } catch { /* non-fatal */ }
  }

  beginTurn(label, convoLength) {
    this.draft = {
      id: Date.now(),
      createdAt: Date.now(),
      label: String(label ?? '').replace(/\s+/g, ' ').trim().slice(0, 60),
      convoLength,
      files: {},
    };
  }

  captureFile(absPath) {
    if (!this.draft) return;
    const p = path.resolve(absPath);
    if (Object.prototype.hasOwnProperty.call(this.draft.files, p)) return;
    try {
      const st = statSync(p);
      if (st.size > MAX_SNAPSHOT_BYTES) {
        this.draft.files[p] = { existed: true, skipped: true, content: null };
      } else {
        this.draft.files[p] = { existed: true, skipped: false, content: readFileSync(p, 'utf8') };
      }
    } catch {
      this.draft.files[p] = { existed: false, skipped: false, content: null };
    }
  }

  commitTurn() {
    const d = this.draft;
    this.draft = null;
    if (!d || !Object.keys(d.files).length) return null;
    this.items.push(d);
    if (this.items.length > MAX_CHECKPOINTS) {
      this.items.splice(0, this.items.length - MAX_CHECKPOINTS);
    }
    this.#save();
    return d;
  }

  list() {
    return this.items;
  }

  undo(ref = null, messages = null) {
    if (!this.items.length) {
      return { ok: false, reason: 'belum ada checkpoint untuk di-undo' };
    }
    let targetIdx = this.items.length - 1;
    if (ref !== null && ref !== undefined && String(ref).trim() !== '') {
      const n = Number.parseInt(String(ref).trim(), 10);
      if (!Number.isInteger(n) || String(n) !== String(ref).trim() || n < 1 || n > this.items.length) {
        return { ok: false, reason: `checkpoint "${ref}" tidak valid (tersedia: 1..${this.items.length})` };
      }
      targetIdx = n - 1;
    }

    const toUndo = this.items.slice(targetIdx);
    const restored = new Set();
    const deleted = new Set();
    const skipped = new Set();

    for (let i = toUndo.length - 1; i >= 0; i--) {
      const cp = toUndo[i];
      for (const [filePath, snap] of Object.entries(cp.files)) {
        if (snap.skipped) {
          skipped.add(filePath);
          continue;
        }
        if (snap.existed) {
          mkdirSync(path.dirname(filePath), { recursive: true });
          writeFileSync(filePath, snap.content);
          deleted.delete(filePath);
          restored.add(filePath);
        } else {
          if (existsSync(filePath)) {
            try { unlinkSync(filePath); } catch { /* ignore */ }
          }
          restored.delete(filePath);
          deleted.add(filePath);
        }
      }
    }

    const target = this.items[targetIdx];
    this.items.splice(targetIdx);
    this.#save();

    if (Array.isArray(messages) && typeof target.convoLength === 'number' && target.convoLength >= 1 && target.convoLength <= messages.length) {
      messages.splice(target.convoLength);
    }

    return {
      ok: true,
      undoneCount: toUndo.length,
      label: target.label,
      restored: [...restored],
      deleted: [...deleted],
      skipped: [...skipped],
    };
  }

  formatList(cwd) {
    if (!this.items.length) return 'belum ada checkpoint pada sesi ini';
    return this.items.map((cp, i) => {
      const when = new Date(cp.createdAt).toISOString().slice(0, 16).replace('T', ' ');
      const files = Object.keys(cp.files).map((f) => path.relative(cwd, f) || f);
      return `${String(i + 1).padStart(2)}. [${when}] "${cp.label}" (${files.length} file: ${files.join(', ')})`;
    }).join('\n');
  }
}

export function formatUndoResult(res, cwd) {
  if (!res.ok) return res.reason;
  const rel = (p) => path.relative(cwd, p) || p;
  const lines = [`undo berhasil (${res.undoneCount} checkpoint dikembalikan — "${res.label}")`];
  for (const f of res.restored) lines.push(`  dipulihkan: ${rel(f)}`);
  for (const f of res.deleted) lines.push(`  dihapus   : ${rel(f)}`);
  for (const f of res.skipped) lines.push(`  dilewati  : ${rel(f)} (>512KB)`);
  return lines.join('\n');
}
