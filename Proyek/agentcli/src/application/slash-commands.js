/**
 * Application Use Case — dispatcher tunggal perintah lokal (`/help`, `/skills`,
 * `/mcp`, `/sandbox`, `/sessions`, `/resume`, `/checkpoints`, `/undo`, `/stats`,
 * `/cost`, `/compact`, `/clear`, `/model`, `/exit`).
 *
 * Mengembalikan hasil terstruktur `{ handled, action, output, ... }` sehingga
 * REPL (ANSI teks) dan TUI (Ink blocks + overlay) berbagi 100% logika yang sama.
 */
import { formatSessions } from '../domain/conversation/session.js';
import { formatTokenCount } from '../domain/conversation/usage.js';

/**
 * Susun teks bantuan sesuai antarmuka (`repl` atau `tui`).
 *
 * @param {'repl'|'tui'} surface
 * @returns {string}
 */
export function formatHelp(surface = 'repl') {
  const common = [
    '/help             tampilkan bantuan ini',
    '/model [f|id]     daftar/pilih/ganti model',
    '/skills [nama]    daftar skill / tampilkan isi',
    '/mcp [reload]     status server MCP & daftar tool eksternal',
    '/sandbox [on|off] status/toggle sandbox run_bash',
    '/sessions         daftar sesi tersimpan',
    '/resume [no|id]   lanjutkan sesi sebelumnya',
    '/checkpoints      daftar checkpoint file yang bisa di-undo',
    '/undo [no]        kembalikan file & percakapan ke sebelum checkpoint',
    '/stats (/cost)    statistik token & estimasi biaya sesi',
    '/compact [fokus]  padatkan riwayat percakapan lama menjadi ringkasan',
    '/clear            reset riwayat percakapan (mulai sesi baru)',
    '/quit (/exit, /q) keluar (atau Ctrl+C / Ctrl+D)',
  ];
  if (surface === 'tui') {
    return [
      ...common,
      'shift+tab         ganti mode auto/confirm',
      'esc               tutup notice',
      'ctrl+c / ctrl+d   keluar kapan saja',
    ].join('\n');
  }
  return [
    'perintah:',
    ...common.map((l) => `  ${l}`),
    'tools: read_file, write_file, edit_file, list_dir, glob, grep, run_bash, skill, web_fetch, web_search',
    'project context: AGENTS.md / CLAUDE.md / GEMINI.md di cwd dimuat otomatis',
    'skills: skills/<nama>/SKILL.md (proyek) atau ~/.config/agentcli/skills/ (global)',
  ].join('\n');
}

/**
 * Eksekusi slash command bila input cocok.
 *
 * @param {import('./agent-session.js').AgentSession} session
 * @param {string} rawInput
 * @param {object} [opts]
 * @param {'repl'|'tui'} [opts.surface='repl']
 * @param {() => Promise<void>} [opts.ensureMcpReady]
 * @param {(u: object) => void} [opts.onUsage]
 * @returns {Promise<{handled: boolean, action?: string, output?: string, tone?: 'info'|'success'|'warn'|'error', arg?: string, sessions?: Array<object>, skills?: Array<object>}>}
 */
export async function dispatchSlashCommand(session, rawInput, {
  surface = 'repl',
  ensureMcpReady,
  onUsage,
} = {}) {
  const text = String(rawInput ?? '').trim();
  if (!text.startsWith('/')) return { handled: false };

  if (text === '/exit' || text === '/quit' || text === '/q') {
    return { handled: true, action: 'exit' };
  }

  if (text === '/help') {
    return { handled: true, action: 'info', output: formatHelp(surface) };
  }

  if (text === '/model' || text.startsWith('/model ')) {
    return { handled: true, action: 'model', arg: text.slice('/model'.length).trim() };
  }

  if (text === '/skills' || text.startsWith('/skills ')) {
    const arg = text.slice('/skills'.length).trim();
    const skills = session.ports.skills.discover(session.cwd);
    if (!arg) {
      if (!skills.length) {
        return {
          handled: true,
          action: 'info',
          tone: 'info',
          output: 'belum ada skill — buat skills/<nama>/SKILL.md (proyek) atau ~/.config/agentcli/skills/<nama>/SKILL.md (global)',
        };
      }
      const listText = skills
        .map((s) => `${s.name} — ${s.description}\n  ${s.source}`)
        .join('\n\n') + '\n\nmuat isi penuh: /skills <nama>';
      return { handled: true, action: 'info', output: listText, skills };
    }
    const body = session.ports.skills.load(session.cwd, arg);
    if (body) return { handled: true, action: 'info', output: body.trim() };
    return {
      handled: true,
      action: 'info',
      tone: 'error',
      output: `skill "${arg}" tidak ditemukan (tersedia: ${skills.map((s) => s.name).join(', ') || 'tidak ada'})`,
    };
  }

  if (text === '/mcp' || text.startsWith('/mcp ')) {
    const arg = text.slice('/mcp'.length).trim();
    await ensureMcpReady?.();
    if (arg === 'reload') await session.mcp?.reload?.();
    const status = session.mcp?.formatStatus?.() ?? 'MCP tidak aktif';
    return {
      handled: true,
      action: 'info',
      tone: arg === 'reload' ? 'success' : 'info',
      output: arg === 'reload' ? `MCP dimuat ulang\n${status}` : status,
    };
  }

  if (text === '/sandbox' || text.startsWith('/sandbox ')) {
    const arg = text.slice('/sandbox'.length).trim().toLowerCase();
    if (arg === 'on' || arg === '1' || arg === 'true') session.sandbox = true;
    else if (arg === 'off' || arg === '0' || arg === 'false') session.sandbox = false;
    else if (arg) {
      return {
        handled: true,
        action: 'info',
        tone: 'warn',
        output: `argumen tidak dikenal "${arg}" — gunakan: /sandbox on | /sandbox off`,
      };
    }
    return {
      handled: true,
      action: 'sandbox-changed',
      output: session.ports.formatSandboxStatus(session.sandbox),
    };
  }

  if (text === '/sessions') {
    return { handled: true, action: 'info', output: formatSessions(session.listSessions()) };
  }

  if (text === '/resume' || text.startsWith('/resume ')) {
    const arg = text.slice('/resume'.length).trim();
    if (!arg) {
      const sessions = session.listSessions();
      const body = formatSessions(sessions);
      return {
        handled: true,
        action: 'resume-prompt',
        sessions,
        output: sessions.length ? `${body}\n\nlanjutkan: /resume <nomor|id>` : body,
      };
    }
    const res = session.resume(arg);
    if (!res.ok) return { handled: true, action: 'info', tone: 'error', output: res.reason };
    return {
      handled: true,
      action: 'history-replaced',
      tone: 'success',
      output: `sesi dimuat: ${res.id} (${res.turns} turn)`,
    };
  }

  if (text === '/checkpoints') {
    return {
      handled: true,
      action: 'info',
      output: session.checkpoints?.formatList(session.cwd) ?? 'checkpoint tidak aktif',
    };
  }

  if (text === '/undo' || text.startsWith('/undo ')) {
    const ref = text.slice('/undo'.length).trim() || null;
    const res = session.undo(ref);
    if (!res.ok) return { handled: true, action: 'info', tone: 'warn', output: res.reason };
    return {
      handled: true,
      action: 'history-replaced',
      tone: 'success',
      output: session.ports.formatUndoResult(res, session.cwd),
    };
  }

  if (text === '/stats' || text === '/cost') {
    return {
      handled: true,
      action: 'info',
      output: session.usage.formatSummary(session.messages, session.client.model),
    };
  }

  if (text === '/compact' || text.startsWith('/compact ')) {
    const instruction = text.slice('/compact'.length).trim();
    try {
      const res = await session.compact(instruction, onUsage);
      if (!res.compacted) return { handled: true, action: 'info', output: res.reason };
      return {
        handled: true,
        action: 'history-replaced',
        tone: 'success',
        output:
          `konteks dipadatkan: ${res.beforeCount} → ${res.afterCount} pesan ` +
          `(~${formatTokenCount(res.beforeTokens)} → ~${formatTokenCount(res.afterTokens)} tok)`,
      };
    } catch (err) {
      return { handled: true, action: 'info', tone: 'error', output: `gagal memadatkan: ${err.message}` };
    }
  }

  if (text === '/clear') {
    session.reset();
    return { handled: true, action: 'cleared', output: 'konteks di-reset' };
  }

  return { handled: false };
}
