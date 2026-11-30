/**
 * Domain Session — identitas sesi, validasi ID, dan pemformatan metadata sesi.
 *
 * Lapisan domain murni: tidak menyentuh disk (persistensi ada di infrastructure/persistence).
 */

/**
 * Validasi ID sesi agar aman dijadikan pengenal/nama file (anti path traversal).
 *
 * @param {string} id
 * @returns {string} id bersih
 */
export function validateSessionId(id) {
  const clean = String(id ?? '').trim();
  if (!clean || clean === '.' || clean === '..' || !/^[a-zA-Z0-9._-]+$/.test(clean)) {
    throw new Error(`Invalid session id: ${id}`);
  }
  return clean;
}

/**
 * Buat ID sesi baru: timestamp urut + suffix acak (dua sesi pada detik yang sama tidak bentrok).
 *
 * @returns {string}
 */
export function createSessionId() {
  const ts = new Date().toISOString().replace(/[-:]/g, '').replace(/\..+$/, '').replace('T', '-');
  const rand = Math.random().toString(36).slice(2, 6);
  return `${ts}-${rand}`;
}

/**
 * Ekstrak ringkasan metadata dari objek sesi mentah.
 *
 * @param {object} data
 * @param {string} fallbackId
 * @returns {{id: string, cwd: string, model: string, updatedAt: number, turns: number, preview: string}}
 */
export function summarizeSession(data, fallbackId = '?') {
  const msgs = Array.isArray(data?.messages) ? data.messages : [];
  const firstUser = msgs.find((m) => m.role === 'user')?.content;
  const preview = typeof firstUser === 'string'
    ? firstUser.replace(/\s+/g, ' ').trim().slice(0, 60)
    : '';
  return {
    id: data?.id ?? fallbackId,
    cwd: data?.cwd ?? '?',
    model: data?.model ?? '?',
    updatedAt: data?.updatedAt ?? 0,
    turns: msgs.filter((m) => m.role === 'user').length,
    preview,
  };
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
