/**
 * Persistensi sesi — riwayat percakapan disimpan ke disk agar bisa dilanjutkan
 * dengan `/resume` setelah agentcli ditutup (padanan `pi --session`).
 *
 * Format: satu file JSON per sesi di ~/.config/agentcli/sessions/<id>.json.
 * File menyimpan pesan protokol apa adanya (system/user/assistant/tool) supaya
 * melanjutkan sesi tidak kehilangan konteks tool.
 *
 * Kenapa banyak file kecil, bukan satu database: cukup dibaca manusia, tidak
 * butuh dependency, dan menghapus satu sesi = hapus satu file.
 */
import { mkdirSync, readdirSync, readFileSync, writeFileSync, unlinkSync } from 'node:fs';
import path from 'node:path';
import { configDir } from './config.js';

/** Batas jumlah sesi yang disimpan; sesi tertua dibuang otomatis. */
const MAX_SESSIONS = 50;

/**
 * Validasi ID sesi agar aman dijadikan nama file (anti path traversal).
 *
 * @param {string} id
 * @returns {string} id bersih
 */
function safeSessionId(id) {
  const clean = String(id ?? '').trim();
  if (!clean || clean === '.' || clean === '..' || !/^[a-zA-Z0-9._-]+$/.test(clean)) {
    throw new Error(`Invalid session id: ${id}`);
  }
  return clean;
}

/**
 * Direktori sesi.
 *
 * @returns {string} path absolut ~/.config/agentcli/sessions
 */
export function sessionsDir() {
  return path.join(configDir(), 'sessions');
}

/**
 * ID sesi baru: timestamp urut + suffix acak (dua sesi di detik yang sama tidak bentrok).
 *
 * @returns {string} id yang aman dipakai sebagai nama file
 */
export function createSessionId() {
  const ts = new Date().toISOString().replace(/[-:]/g, '').replace(/\..+$/, '').replace('T', '-');
  const rand = Math.random().toString(36).slice(2, 6);
  return `${ts}-${rand}`;
}

/**
 * Simpan (atau timpa) satu sesi.
 *
 * @param {object} session
 * @param {string} session.id       - id sesi (dari createSessionId atau hasil loadSession)
 * @param {string} session.cwd      - direktori kerja saat sesi berjalan
 * @param {string} session.model    - model yang aktif
 * @param {Array<object>} session.messages - riwayat message protokol OpenAI
 * @returns {string} id sesi yang disimpan
 */
export function saveSession({ id, cwd, model, messages }) {
  const safeId = safeSessionId(id);
  const dir = sessionsDir();
  mkdirSync(dir, { recursive: true });
  const payload = {
    id: safeId,
    cwd,
    model,
    updatedAt: Date.now(),
    messages,
  };
  writeFileSync(path.join(dir, `${safeId}.json`), JSON.stringify(payload));
  pruneSessions();
  return safeId;
}

/**
 * Hapus sesi terlama kalau melewati MAX_SESSIONS. Kegagalan prune tidak boleh
 * menggagalkan penyimpanan sesi aktif.
 */
function pruneSessions() {
  try {
    const files = readdirSync(sessionsDir())
      .filter((f) => f.endsWith('.json'))
      .map((f) => {
        const p = path.join(sessionsDir(), f);
        try {
          return { file: p, updatedAt: JSON.parse(readFileSync(p, 'utf8')).updatedAt ?? 0 };
        } catch {
          return { file: p, updatedAt: 0 };
        }
      })
      .sort((a, b) => b.updatedAt - a.updatedAt);
    for (const old of files.slice(MAX_SESSIONS)) {
      try { unlinkSync(old.file); } catch { /* biarkan, bukan operasi kritis */ }
    }
  } catch { /* direktori belum ada / tidak terbaca */ }
}

/**
 * Daftar sesi, terbaru dulu.
 *
 * @param {object} [opts]
 * @param {string} [opts.cwd]  - hanya sesi dari direktori kerja ini
 * @param {number} [opts.limit=20]
 * @returns {Array<{id: string, cwd: string, model: string, updatedAt: number, turns: number}>}
 */
export function listSessions({ cwd, limit = 20 } = {}) {
  let files;
  try {
    files = readdirSync(sessionsDir()).filter((f) => f.endsWith('.json'));
  } catch {
    return [];
  }
  const out = [];
  for (const f of files) {
    try {
      const data = JSON.parse(readFileSync(path.join(sessionsDir(), f), 'utf8'));
      if (cwd && data.cwd !== cwd) continue;
      const msgs = Array.isArray(data.messages) ? data.messages : [];
      const firstUser = msgs.find((m) => m.role === 'user')?.content;
      const preview = typeof firstUser === 'string'
        ? firstUser.replace(/\s+/g, ' ').trim().slice(0, 60)
        : '';
      out.push({
        id: data.id ?? f.replace(/\.json$/, ''),
        cwd: data.cwd ?? '?',
        model: data.model ?? '?',
        updatedAt: data.updatedAt ?? 0,
        turns: msgs.filter((m) => m.role === 'user').length,
        preview,
      });
    } catch { /* file rusak: lewati */ }
  }
  out.sort((a, b) => b.updatedAt - a.updatedAt);
  return out.slice(0, limit);
}

/**
 * Muat isi sesi berdasarkan:
 *   - id persis (`20261130-131500-ab12`)
 *   - prefix id yang unik
 *   - nomor urut pada listSessions() (1 = terbaru)
 *
 * @param {string|number} ref
 * @returns {{id: string, cwd: string, model: string, messages: Array<object>}|null}
 */
export function loadSession(ref) {
  let key = String(ref ?? '').trim();
  if (!key) return null;
  if (key === 'latest' || key === 'last') key = '1';

  const all = listSessions({ limit: MAX_SESSIONS });
  const byNumber = Number.parseInt(key, 10);
  if (Number.isInteger(byNumber) && String(byNumber) === key && byNumber >= 1 && byNumber <= all.length) {
    return readSession(all[byNumber - 1].id);
  }
  const exact = all.find((s) => s.id === key);
  if (exact) return readSession(exact.id);
  const prefixed = all.filter((s) => s.id.startsWith(key));
  return prefixed.length === 1 ? readSession(prefixed[0].id) : null;
}

/**
 * Baca satu file sesi.
 *
 * @param {string} id
 * @returns {object|null}
 */
function readSession(id) {
  try {
    const safeId = safeSessionId(id);
    return JSON.parse(readFileSync(path.join(sessionsDir(), `${safeId}.json`), 'utf8'));
  } catch {
    return null;
  }
}

/**
 * Format daftar sesi untuk ditampilkan di REPL maupun TUI.
 *
 * @param {Array<{id: string, cwd: string, model: string, updatedAt: number, turns: number, preview?: string}>} sessions
 * @returns {string}
 */
export function formatSessions(sessions) {
  if (!sessions.length) return 'belum ada sesi tersimpan';
  return sessions.map((s, i) => {
    const when = s.updatedAt ? new Date(s.updatedAt).toISOString().slice(0, 16).replace('T', ' ') : '?';
    const shortModel = String(s.model).split('/').pop();
    const head = `${String(i + 1).padStart(2)}. ${s.id} (${s.turns} turn · ${shortModel} · ${when})`;
    return s.preview ? `${head}\n    "${s.preview}" — ${s.cwd}` : `${head}\n    ${s.cwd}`;
  }).join('\n');
}

/**
 * Konversi array message protokol OpenAI menjadi blok render TUI.
 * Dipakai saat `/resume` atau `--resume` agar riwayat yang dimuat terlihat di layar.
 *
 * @param {Array<object>} messages
 * @returns {Array<object>}
 */
export function messagesToBlocks(messages) {
  const blocks = [];
  const callById = new Map();
  for (const m of messages ?? []) {
    if (m.role === 'user' && m.content) {
      blocks.push({ kind: 'user', text: String(m.content) });
    } else if (m.role === 'assistant') {
      if (m.content) blocks.push({ kind: 'assistant', text: String(m.content) });
      for (const tc of m.tool_calls ?? []) {
        let args = {};
        try { args = JSON.parse(tc.function?.arguments || '{}'); } catch { /* empty */ }
        callById.set(tc.id, { name: tc.function?.name ?? 'tool', args });
      }
    } else if (m.role === 'tool') {
      const meta = callById.get(m.tool_call_id) ?? { name: 'tool', args: {} };
      const text = String(m.content ?? '');
      blocks.push({
        kind: 'tool',
        name: meta.name,
        args: meta.args,
        result: text,
        error: text.startsWith('ERROR:'),
      });
    }
  }
  return blocks;
}
