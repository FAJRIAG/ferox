/**
 * Application Aggregate Coordinator — `AgentSession`.
 *
 * Satu sumber kebenaran untuk state sesi aktif di seluruh antarmuka (REPL, TUI, Headless):
 *   - identitas sesi (`id`) & riwayat pesan protokol (`messages`)
 *   - statistik token/biaya (`usage`)
 *   - checkpoint file (`checkpoints`)
 *   - mode sandbox (`sandbox`) & gateway MCP (`mcp`)
 *
 * Seluruh invarian lintas-submodul dijaga di sini:
 *   - `reset()` selalu membuat ID baru + reset checkpoint + reset usage + rebuild system prompt
 *   - `resume()` selalu menjaga system prompt di indeks 0 + menyinkronkan checkpoint ke ID sesi baru
 */
import { createSessionId } from '../domain/conversation/session.js';
import { countUserTurns } from '../domain/conversation/message.js';
import { UsageTracker } from '../domain/conversation/usage.js';
import { buildSystem } from './build-system-prompt.js';
import { TOOL_DEFS } from './tool-registry.js';
import { compactMessages } from './compact-history.js';

export class AgentSession {
  /**
   * @param {object} opts
   * @param {object} opts.client
   * @param {string} opts.cwd
   * @param {boolean} [opts.sandbox=false]
   * @param {object} opts.ports
   * @param {object} opts.ports.sessions       - SessionRepositoryPort
   * @param {(sid: string) => object} opts.ports.createCheckpoints
   * @param {object} opts.ports.skills         - { discover(cwd), load(cwd, name) }
   * @param {(cwd: string) => string} opts.ports.loadProjectContext
   * @param {Function} opts.ports.executeTool
   * @param {(enabled: boolean) => string} opts.ports.formatSandboxStatus
   * @param {(res: object, cwd: string) => string} opts.ports.formatUndoResult
   * @param {object|null} [opts.mcp=null]
   */
  constructor({ client, cwd, sandbox = false, ports, mcp = null }) {
    this.client = client;
    this.cwd = cwd;
    this.ports = ports;
    this.sandbox = Boolean(sandbox);
    this.mcp = mcp;
    this.id = createSessionId();
    this.usage = new UsageTracker();
    this.checkpoints = ports.createCheckpoints ? ports.createCheckpoints(this.id) : null;
    this.messages = [{ role: 'system', content: this.buildSystemPrompt() }];
  }

  buildSystemPrompt() {
    return buildSystem(this.cwd, {
      loadProjectContext: this.ports.loadProjectContext,
      discoverSkills: this.ports.skills?.discover,
    });
  }

  allTools() {
    return [...TOOL_DEFS, ...(this.mcp?.toolDefs() ?? [])];
  }

  recordUsage(u) {
    this.usage.record(u, this.client.model);
  }

  /** Simpan sesi bila sudah ada minimal 1 giliran user (atau paksa saat overwrite pasca-undo). */
  save({ force = false } = {}) {
    if (!this.ports.sessions) return;
    if (!force && !this.messages.some((m) => m.role === 'user')) return;
    try {
      this.ports.sessions.save({
        id: this.id,
        cwd: this.cwd,
        model: this.client.model,
        messages: this.messages,
      });
    } catch { /* non-fatal */ }
  }

  listSessions(opts) {
    return this.ports.sessions ? this.ports.sessions.list(opts) : [];
  }

  /** Reset konteks + mulai sesi baru (sesi lama tetap aman di disk). */
  reset() {
    this.messages.splice(0, this.messages.length, { role: 'system', content: this.buildSystemPrompt() });
    this.id = createSessionId();
    this.checkpoints?.reset(this.id);
    this.usage.reset();
  }

  /** Muat ulang sesi berdasarkan nomor urut, ID penuh, prefix unik, atau `true` (terbaru). */
  resume(ref) {
    const key = ref === true ? '1' : String(ref ?? '').trim();
    const loaded = this.ports.sessions ? this.ports.sessions.load(key) : null;
    if (!loaded) {
      return { ok: false, ref: key, reason: `sesi "${key}" tidak ditemukan` };
    }
    const restored = Array.isArray(loaded.messages) ? [...loaded.messages] : [];
    if (restored[0]?.role !== 'system') {
      restored.unshift({ role: 'system', content: this.buildSystemPrompt() });
    }
    this.messages.splice(0, this.messages.length, ...restored);
    this.id = loaded.id;
    this.checkpoints?.reset(this.id);
    this.usage.reset();
    return { ok: true, id: this.id, turns: countUserTurns(this.messages) };
  }

  /** Kembalikan file & percakapan ke sebelum checkpoint. */
  undo(ref = null) {
    if (!this.checkpoints) return { ok: false, reason: 'checkpoint tidak aktif' };
    const res = this.checkpoints.undo(ref, this.messages);
    if (res.ok) this.save({ force: true });
    return res;
  }

  /** Padatkan riwayat percakapan lama lewat LLM. */
  async compact(instruction = '', onUsage) {
    const res = await compactMessages(this.client, this.messages, {
      instruction,
      onUsage: (u) => {
        this.recordUsage(u);
        onUsage?.(u);
      },
    });
    if (res.compacted) this.save();
    return res;
  }

  close() {
    this.mcp?.closeAll?.();
  }
}
