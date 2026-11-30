/**
 * Fitness Test Arsitektur Clean + DDD untuk `Proyek/agentcli/src/`.
 *
 * 1. Memverifikasi secara statis bahwa seluruh import di 4 lapisan mematuhi
 *    Dependency Rule:
 *      - `domain/`         → HANYA `domain/` (0 node:*, 0 UI, 0 infra, 0 app)
 *      - `application/`    → HANYA `domain/` & `application/` (0 node:*, 0 UI, 0 infra, 0 interfaces)
 *      - `infrastructure/` → HANYA `domain/`, `infrastructure/`, & Node stdlib (0 app, 0 interfaces, 0 UI)
 *      - `interfaces/`     → boleh merakit semua lapisan (Composition Root + Delivery)
 * 2. Membuktikan Dependency Inversion secara nyata: menjalankan `AgentSession`,
 *    `runTurn()`, dan `dispatchSlashCommand()` 100% di memori tanpa disk/HTTP/OS.
 */
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';

const SRC_ROOT = path.resolve('Proyek/agentcli/src');

function listSourceFiles(dir) {
  const out = [];
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) out.push(...listSourceFiles(p));
    else if ((e.name.endsWith('.js') || e.name.endsWith('.jsx')) && !e.name.endsWith('.mjs')) out.push(p);
  }
  return out;
}

function extractImports(source) {
  const specs = [];
  const re = /(?:import\s+(?:[\s\S]*?\s+from\s+)?|import\s*\(\s*)['"]([^'"]+)['"]/g;
  let m;
  while ((m = re.exec(source)) !== null) specs.push(m[1]);
  return specs;
}

function layerOf(absPath) {
  const rel = path.relative(SRC_ROOT, absPath);
  return rel.split(path.sep)[0];
}

// 1. Root `src/` hanya boleh berisi tepat 4 folder DDD (tanpa file datar tersisa)
const topEntries = readdirSync(SRC_ROOT).sort();
assert.deepEqual(topEntries, ['application', 'domain', 'infrastructure', 'interfaces'],
  `src/ harus hanya berisi 4 lapisan DDD, ditemukan: ${topEntries.join(', ')}`);

// 2. Audit seluruh import di setiap lapisan
const files = listSourceFiles(SRC_ROOT);
assert.ok(files.length >= 20, `ekspektasi >=20 file sumber DDD, ditemukan ${files.length}`);

const violations = [];
for (const file of files) {
  const layer = layerOf(file);
  const relFile = path.relative(SRC_ROOT, file);
  const imports = extractImports(readFileSync(file, 'utf8'));

  for (const spec of imports) {
    const isNode = spec.startsWith('node:');
    const isUiPkg = spec === 'react' || spec === 'ink' || spec === 'ink-spinner';
    const targetLayer = spec.startsWith('.')
      ? layerOf(path.resolve(path.dirname(file), spec))
      : null;

    if (layer === 'domain') {
      if (isNode || isUiPkg || (targetLayer && targetLayer !== 'domain')) {
        violations.push(`${relFile} (domain) tidak boleh import "${spec}"`);
      }
    } else if (layer === 'application') {
      if (isNode || isUiPkg || (targetLayer && targetLayer !== 'domain' && targetLayer !== 'application')) {
        violations.push(`${relFile} (application) tidak boleh import "${spec}"`);
      }
    } else if (layer === 'infrastructure') {
      if (isUiPkg || (targetLayer && targetLayer !== 'domain' && targetLayer !== 'infrastructure')) {
        violations.push(`${relFile} (infrastructure) tidak boleh import "${spec}"`);
      }
    }
  }
}

assert.deepEqual(violations, [], `Pelanggaran DDD Dependency Rule:\n${violations.join('\n')}`);

// 3. Uji Dependency Inversion murni (100% in-memory, 0 disk, 0 network)
const { AgentSession } = await import('../Proyek/agentcli/src/application/agent-session.js');
const { runTurn } = await import('../Proyek/agentcli/src/application/run-turn.js');
const { dispatchSlashCommand } = await import('../Proyek/agentcli/src/application/slash-commands.js');

const memSessions = new Map();
let savedCount = 0;
let toolInvocations = 0;

const fakeClient = {
  baseURL: 'memory://stub',
  model: 'openai/gpt-4o-mini',
  async chat(msgs, _tools, { onDelta, onUsage } = {}) {
    onUsage?.({ promptTokens: 100, completionTokens: 20, totalTokens: 120, estimated: false });
    const last = msgs.at(-1);
    if (last.role === 'tool') {
      onDelta?.('hasil: ');
      onDelta?.(last.content);
      return { role: 'assistant', content: `hasil: ${last.content}` };
    }
    return {
      role: 'assistant',
      content: null,
      tool_calls: [{ id: 'c1', type: 'function', function: { name: 'read_file', arguments: '{"path":"a.txt"}' } }],
    };
  },
};

const session = new AgentSession({
  client: fakeClient,
  cwd: '/virtual/project',
  ports: {
    sessions: {
      save(s) { savedCount++; memSessions.set(s.id, structuredClone(s)); return s.id; },
      list() { return [...memSessions.values()].map((s) => ({ id: s.id, cwd: s.cwd, model: s.model, updatedAt: Date.now(), turns: 1 })); },
      load(ref) { return memSessions.get(ref) ?? [...memSessions.values()][0] ?? null; },
    },
    createCheckpoints: () => ({
      reset() {}, beginTurn() {}, captureFile() {}, commitTurn() { return null; },
      list() { return []; }, undo() { return { ok: false, reason: 'kosong' }; }, formatList() { return 'kosong'; },
    }),
    skills: {
      discover: () => [{ name: 'demo', description: 'Skill in-memory', source: '/virtual/skills/demo', body: 'Isi demo' }],
      load: (_cwd, name) => (name === 'demo' ? 'Isi demo' : null),
    },
    loadProjectContext: () => 'Aturan proyek virtual',
    executeTool: async (name, args) => { toolInvocations++; return `${name}(${args.path})=OK`; },
    formatSandboxStatus: (on) => `sandbox=${on}`,
    formatUndoResult: (r) => r.reason,
  },
});

assert.match(session.messages[0].content, /Aturan proyek virtual/);
assert.match(session.messages[0].content, /- demo: Skill in-memory/);

const deltas = [];
const res = await runTurn(session, 'baca a.txt', {
  confirm: async () => true,
  observer: { onDelta: (t) => deltas.push(t) },
});
assert.equal(res.converged, true);
assert.equal(toolInvocations, 1);
assert.equal(savedCount, 1);
assert.equal(deltas.join(''), 'hasil: read_file(a.txt)=OK');
assert.equal(session.usage.totalTokens, 240);

const statsCmd = await dispatchSlashCommand(session, '/stats');
assert.equal(statsCmd.handled, true);
assert.match(statsCmd.output, /total token\s*: 240/);

const skillCmd = await dispatchSlashCommand(session, '/skills demo');
assert.equal(skillCmd.output, 'Isi demo');

const sbCmd = await dispatchSlashCommand(session, '/sandbox on');
assert.equal(session.sandbox, true);
assert.equal(sbCmd.output, 'sandbox=true');

console.log(`PASS test_agentcli_architecture (${files.length} source files audited, 0 boundary violations)`);
