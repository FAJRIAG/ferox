/**
 * Checkpointing & undo (`/checkpoints`, `/undo [no]`).
 *
 * Setiap kali tool `write_file` atau `edit_file` akan menulis ke disk, kondisi
 * asli file di-snapshot sekali per giliran (turn). Kalau hasil edit tidak sesuai,
 * `/undo` mengembalikan semua file yang berubah pada giliran tersebut (file baru
 * dihapus, file lama dipulihkan persis) dan memundurkan riwayat percakapan.
 *
 * Disimpan di ~/.config/agentcli/checkpoints/<sessionId>.json agar tetap
 * bertahan saat sesi di-`/resume`.
 */
import { mkdirSync, readFileSync, writeFileSync, statSync, unlinkSync, existsSync } from 'node:fs';
import path from 'node:path';
import { configDir } from './config.js';

const MAX_CHECKPOINTS = 30;
const MAX_SNAPSHOT_BYTES = 512 * 1024;

function checkpointsDir() {
  return path.join(configDir(), 'checkpoints');
}

function safeId(id) {
  const clean = String(id ?? '').trim();
  if (!clean || clean === '.' || clean === '..' || !/^[a-zA-Z0-9._-]+$/.test(clean)) {
    throw new Error(`Invalid checkpoint session id: ${id}`);
  }
  return clean;
}

export class CheckpointStore {
  /**
   * @param {string} sessionId
   */
  constructor(sessionId) {
    this.items = [];
    this.draft = null;
    this.sessionId = null;
    this.reset(sessionId);
  }

  /**
   * Pindah ke sessionId baru (mis. saat `/clear` atau `/resume`) dan muat
   * checkpoint milik sesi tersebut bila ada di disk.
   *
   * @param {string} sessionId
   */
  reset(sessionId) {
    this.sessionId = safeId(sessionId);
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

  /**
   * Mulai rekaman turn baru sebelum pesan user dikirim ke model.
   *
   * @param {string} label       - teks permintaan user
   * @param {number} convoLength - panjang array messages sebelum turn ini dimulai
   */
  beginTurn(label, convoLength) {
    this.draft = {
      id: Date.now(),
      createdAt: Date.now(),
      label: String(label ?? '').replace(/\s+/g, ' ').trim().slice(0, 60),
      convoLength,
      files: {},
    };
  }

  /**
   * Snapshot satu file sebelum dimodifikasi.
   * Hanya merekam kondisi PERTAMA dalam satu turn agar beberapa edit beruntun
   * tetap kembali ke kondisi awal sebelum turn.
   *
   * @param {string} absPath - path absolut file target
   */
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

  /**
   * Simpan draft turn ke daftar checkpoint bila ada minimal satu file yang berubah.
   *
   * @returns {object|null} checkpoint tersimpan, atau null bila turn tidak mengubah file
   */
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

  /** @returns {Array<object>} */
  list() {
    return this.items;
  }

  /**
   * Kembalikan perubahan file dari checkpoint terakhir atau dari checkpoint bernomor `ref`
   * (1-based) secara berurutan mundur (cascade), sekaligus mundurkan `messages` jika diberikan.
   *
   * @param {string|number|null} [ref]  - nomor 1-based (null = checkpoint terakhir)
   * @param {Array<object>|null} [messages] - array percakapan yang ikut dimundurkan
   * @returns {{ok: boolean, reason?: string, undoneCount?: number, restored?: string[], deleted?: string[], skipped?: string[], label?: string}}
   */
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

    // Proses mundur dari terbaru ke targetIdx supaya kondisi file konsisten.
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

  /**
   * Format daftar checkpoint untuk perintah `/checkpoints`.
   *
   * @param {string} cwd
   * @returns {string}
   */
  formatList(cwd) {
    if (!this.items.length) return 'belum ada checkpoint pada sesi ini';
    return this.items.map((cp, i) => {
      const when = new Date(cp.createdAt).toISOString().slice(0, 16).replace('T', ' ');
      const files = Object.keys(cp.files).map((f) => path.relative(cwd, f) || f);
      return `${String(i + 1).padStart(2)}. [${when}] "${cp.label}" (${files.length} file: ${files.join(', ')})`;
    }).join('\n');
  }
}

/**
 * Format hasil undo menjadi teks yang enak dibaca di REPL & TUI.
 *
 * @param {ReturnType<CheckpointStore['undo']>} res
 * @param {string} cwd
 * @returns {string}
 */
export function formatUndoResult(res, cwd) {
  if (!res.ok) return res.reason;
  const rel = (p) => path.relative(cwd, p) || p;
  const lines = [`undo berhasil (${res.undoneCount} checkpoint dikembalikan — "${res.label}")`];
  for (const f of res.restored) lines.push(`  dipulihkan: ${rel(f)}`);
  for (const f of res.deleted) lines.push(`  dihapus   : ${rel(f)}`);
  for (const f of res.skipped) lines.push(`  dilewati  : ${rel(f)} (>512KB)`);
  return lines.join('\n');
}
