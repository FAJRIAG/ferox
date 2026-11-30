/**
 * Infrastructure Persistence — repositori sesi berbasis file JSON di disk.
 *
 * Mengimplementasikan `SessionRepositoryPort` dari `domain/ports.js`.
 * Satu file JSON per sesi di `~/.config/agentcli/sessions/<id>.json`.
 */
import { mkdirSync, readdirSync, readFileSync, writeFileSync, unlinkSync } from 'node:fs';
import path from 'node:path';
import { sessionsDir } from '../config/paths.js';
import { validateSessionId, summarizeSession } from '../../domain/conversation/session.js';

const MAX_SESSIONS = 50;

function pruneSessions() {
  try {
    const dir = sessionsDir();
    const files = readdirSync(dir)
      .filter((f) => f.endsWith('.json'))
      .map((f) => {
        const p = path.join(dir, f);
        try {
          return { file: p, updatedAt: JSON.parse(readFileSync(p, 'utf8')).updatedAt ?? 0 };
        } catch {
          return { file: p, updatedAt: 0 };
        }
      })
      .sort((a, b) => b.updatedAt - a.updatedAt);
    for (const old of files.slice(MAX_SESSIONS)) {
      try { unlinkSync(old.file); } catch { /* non-fatal */ }
    }
  } catch { /* direktori belum ada */ }
}

function readSession(id) {
  try {
    const safeId = validateSessionId(id);
    return JSON.parse(readFileSync(path.join(sessionsDir(), `${safeId}.json`), 'utf8'));
  } catch {
    return null;
  }
}

export function saveSession({ id, cwd, model, messages }) {
  const safeId = validateSessionId(id);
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

export function listSessions({ cwd, limit = 20 } = {}) {
  const dir = sessionsDir();
  let files;
  try {
    files = readdirSync(dir).filter((f) => f.endsWith('.json'));
  } catch {
    return [];
  }
  const out = [];
  for (const f of files) {
    try {
      const data = JSON.parse(readFileSync(path.join(dir, f), 'utf8'));
      if (cwd && data.cwd !== cwd) continue;
      out.push(summarizeSession(data, f.replace(/\.json$/, '')));
    } catch { /* file rusak: lewati */ }
  }
  out.sort((a, b) => b.updatedAt - a.updatedAt);
  return out.slice(0, limit);
}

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

/** Adapter objek yang memenuhi kontrak `SessionRepositoryPort`. */
export const fileSessionRepository = {
  save: saveSession,
  list: listSessions,
  load: loadSession,
};
