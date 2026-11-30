/**
 * Black-box Parity, PTY TUI, & DDD Architecture Audit
 * untuk `Proyek/ferox`.
 */
import assert from 'node:assert/strict';
import http from 'node:http';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';

const RS_SRC = path.resolve('Proyek/ferox/src');
const RS_BIN = path.resolve('Proyek/ferox/target/release/ferox');

// ── 1. Audit DDD Dependency Rule statis pada seluruh file `.rs` ──────────────
function listRs(dir) {
  const out = [];
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) out.push(...listRs(p));
    else if (e.name.endsWith('.rs')) out.push(p);
  }
  return out;
}

const rsFiles = listRs(RS_SRC);
const violations = [];
for (const file of rsFiles) {
  const rel = path.relative(RS_SRC, file);
  const layer = rel.split(path.sep)[0];
  const src = readFileSync(file, 'utf8');
  const uses = [...src.matchAll(/^\s*use\s+([^;]+);/gm)].map((m) => m[1]);

  for (const u of uses) {
    if (layer === 'domain') {
      if (/(tokio|reqwest|ratatui|crossterm|rustyline|std::fs|crate::application|crate::infrastructure|crate::interfaces)/.test(u)) {
        violations.push(`${rel} (domain) tidak boleh use "${u}"`);
      }
    } else if (layer === 'application') {
      if (/(tokio|reqwest|ratatui|crossterm|rustyline|std::fs|crate::infrastructure|crate::interfaces)/.test(u)) {
        violations.push(`${rel} (application) tidak boleh use "${u}"`);
      }
    } else if (layer === 'infrastructure') {
      if (/(ratatui|crossterm|rustyline|crate::application|crate::interfaces)/.test(u)) {
        violations.push(`${rel} (infrastructure) tidak boleh use "${u}"`);
      }
    }
  }
}
assert.deepEqual(violations, [], `Pelanggaran DDD Rust:\n${violations.join('\n')}`);

// ── 2. CLI --help & --version keluar 0 tanpa API key ─────────────────────────
const tmp = mkdtempSync(path.join(tmpdir(), 'ferox-e2e-'));
const proj = path.join(tmp, 'proj');
mkdirSync(path.join(proj, '.ferox'), { recursive: true });

function runChild(cmd, args, { cwd, env, input = null }) {
  return new Promise((resolve) => {
    const child = spawn(cmd, args, { cwd, env, stdio: [input === null ? 'ignore' : 'pipe', 'pipe', 'pipe'] });
    let stdout = '', stderr = '';
    child.stdout.on('data', (c) => { stdout += c; });
    child.stderr.on('data', (c) => { stderr += c; });
    child.on('close', (status) => resolve({ status, stdout, stderr }));
    if (input !== null) child.stdin.end(input);
  });
}

try {
  const cleanEnv = { PATH: process.env.PATH, HOME: tmp, FEROX_HOME: path.join(tmp, 'empty-home'), FEROX_NO_UPDATE_CHECK: '1' };
  const h = spawnSync(RS_BIN, ['--help'], { encoding: 'utf8', env: cleanEnv });
  assert.equal(h.status, 0);
  assert.match(h.stdout, /--sandbox/);
  assert.match(h.stdout, /--setup/);
  assert.match(h.stdout, /--update/);
  assert.match(h.stdout, /--reset/);
  const v = spawnSync(RS_BIN, ['--version'], { encoding: 'utf8', env: cleanEnv });
  assert.equal(v.status, 0);
  assert.match(v.stdout, /ferox \d+\.\d+\.\d+/);

  // Pastikan tidak ada provider pribadi yang di-hardcode saat belum di-setup
  const noCfg = spawnSync(RS_BIN, ['-p', 'halo'], { encoding: 'utf8', env: cleanEnv });
  assert.notEqual(noCfg.status, 0, 'Harus menolak jalan tanpa config/provider (zero hardcode)');
  assert.match(noCfg.stderr, /--setup/);

  // ── 3. Fake MCP stdio server + stub OpenAI SSE server ──────────────────────
  const fakeMcp = path.join(tmp, 'fake-mcp.mjs');
  writeFileSync(fakeMcp, `
import readline from 'node:readline';
const rl = readline.createInterface({ input: process.stdin });
rl.on('line', (line) => {
  if (!line.trim()) return;
  const req = JSON.parse(line);
  if (req.id == null) return;
  let result;
  if (req.method === 'initialize') result = { protocolVersion: '2024-11-05', capabilities: { tools: {} } };
  else if (req.method === 'tools/list') result = { tools: [{ name: 'add', description: 'Add', inputSchema: { type: 'object', properties: { a: { type: 'number' }, b: { type: 'number' } } } }] };
  else if (req.method === 'tools/call') result = { content: [{ type: 'text', text: String(Number(req.params.arguments.a) + Number(req.params.arguments.b)) }] };
  process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: req.id, result }) + '\\n');
});
`);
  writeFileSync(path.join(proj, '.ferox', 'mcp.json'), JSON.stringify({
    mcpServers: { calc: { command: 'node', args: [fakeMcp] } },
  }));

  let sawBodies = [];
  let retryHits = 0;
  const server = http.createServer((req, res) => {
    if (req.url === '/v1/models') {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ data: [{ id: 'openai/gpt-4o' }, { id: 'openai/gpt-4o-mini' }] }));
      return;
    }
    let body = '';
    req.on('data', (c) => { body += c; });
    req.on('end', () => {
      const parsed = JSON.parse(body);
      sawBodies.push(parsed);
      const last = parsed.messages.at(-1);
      const text = String(last?.content ?? '');

      // Simulasi HTTP 429 transient error (harus auto-retry dan pulih pada percobaan ke-2)
      if (text.includes('uji-retry-429') && retryHits === 0) {
        retryHits += 1;
        res.writeHead(429, { 'content-type': 'application/json' });
        res.end(JSON.stringify({ error: { message: 'rate limited temporarily' } }));
        return;
      }

      if (parsed.stream) {
        res.writeHead(200, { 'content-type': 'text/event-stream' });
        if (text.includes('slow-stream')) {
          res.write('data: ' + JSON.stringify({ choices: [{ delta: { content: 'mulai-pelan ' } }] }) + '\n\n');
          const timer = setTimeout(() => {
            if (!res.writableEnded) {
              res.write('data: ' + JSON.stringify({ choices: [{ delta: { content: 'selesai-lambat' } }] }) + '\n\n');
              res.write('data: [DONE]\n\n');
              res.end();
            }
          }, 10000);
          req.on('close', () => clearTimeout(timer));
          return;
        }
        if (last.role === 'tool') {
          res.write('data: ' + JSON.stringify({ choices: [{ delta: { content: `hasil-mcp=${last.content}` } }] }) + '\n\n');
        } else if (text.includes('hitung-mcp')) {
          res.write('data: ' + JSON.stringify({ choices: [{ delta: { reasoning_content: 'pakai calc' } }] }) + '\n\n');
          res.write('data: ' + JSON.stringify({
            choices: [{ delta: { tool_calls: [{ index: 0, id: 'mc1', function: { name: 'mcp__calc__add', arguments: '{"a":19,"b":23}' } }] } }],
          }) + '\n\n');
        } else if (text.includes('buat-file')) {
          res.write('data: ' + JSON.stringify({
            choices: [{ delta: { tool_calls: [{ index: 0, id: 'wf1', function: { name: 'write_file', arguments: '{"path":"note.txt","content":"halo-rust\\n"}' } }] } }],
          }) + '\n\n');
        } else {
          res.write('data: ' + JSON.stringify({ choices: [{ delta: { content: `echo(${parsed.messages.length}): ${text}` } }] }) + '\n\n');
        }
        res.write('data: ' + JSON.stringify({ choices: [], usage: { prompt_tokens: 50, completion_tokens: 10, total_tokens: 60 } }) + '\n\n');
        res.write('data: [DONE]\n\n');
        res.end();
        return;
      }

      const content = text.includes('Summarize this earlier')
        ? '- Ringkasan sesi Rust'
        : `echo(${parsed.messages.length}): ${text}`;
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({
        choices: [{ message: { role: 'assistant', content } }],
        usage: { prompt_tokens: 50, completion_tokens: 10, total_tokens: 60 },
      }));
    });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const port = server.address().port;
  const env = { ...process.env, FEROX_HOME: tmp, OPENAI_API_KEY: 'k', FEROX_RETRY_BASE_MS: '40', FEROX_NO_UPDATE_CHECK: '1' };
  const baseArgs = ['--provider', 'openai', '--base-url', `http://127.0.0.1:${port}/v1`, '--model', 'openai/gpt-4o-mini'];

  try {
    // 4. E2E Headless dengan SSE reasoning + MCP tool call
    const hl = await runChild(RS_BIN, [...baseArgs, '-p', 'hitung-mcp'], { cwd: proj, env });
    assert.equal(hl.status, 0, hl.stderr);
    assert.match(hl.stdout, /hasil-mcp=42/);
    assert.match(hl.stderr, /mcp__calc__add/);

    // 4b. E2E Auto-Retry HTTP 429: percobaan pertama 429 → retry otomatis berhasil
    const retryRun = await runChild(RS_BIN, [...baseArgs, '-p', 'uji-retry-429'], { cwd: proj, env });
    assert.equal(retryRun.status, 0, retryRun.stderr);
    assert.match(retryRun.stdout, /echo\(\d+\): uji-retry-429/);
    assert.match(retryRun.stderr, /429/, 'Stderr harus melaporkan status retry 429');

    // 5. E2E REPL Rust: buat file → /checkpoints → /undo → chat multi-turn → /stats → /compact → /quit
    const replRs = await runChild(RS_BIN, [...baseArgs, '--repl'], {
      cwd: proj,
      env,
      input: 'buat-file\n/checkpoints\n/undo\nturn-alpha\nturn-beta\nturn-gamma\n/stats\n/compact\n/mcp\n/sandbox on\n/q\n',
    });
    assert.equal(replRs.status, 0, replRs.stderr);
    assert.match(replRs.stdout, /note\.txt/);
    assert.match(replRs.stdout, /undo berhasil/);
    assert.match(replRs.stdout, /konteks dipadatkan:/);
    assert.match(replRs.stdout, /mcp__calc__add/);
    assert.match(replRs.stdout, /sandbox run_bash: AKTIF/);
    assert.match(replRs.stdout, /Lanjutkan sesi\s*:\s*.*ferox --repl --resume \S+/, 'Keluar REPL (/q) harus menampilkan perintah --resume sesi');

    // 6. Session persistence (--resume) + verifikasi config.json persisten (`/sandbox on` tetap ingat!)
    const replBackRs = await runChild(RS_BIN, [...baseArgs, '--repl', '--resume'], {
      cwd: proj,
      env,
      input: 'lanjut-sesi-rust\n/config\n/stats\n/quit\n',
    });
    assert.equal(replBackRs.status, 0, replBackRs.stderr);
    assert.match(replBackRs.stdout, /sesi dimuat:/, 'Rust harus bisa memuat kembali sesi tersimpan');
    assert.match(replBackRs.stdout, /echo\(\d+\): lanjut-sesi-rust/);
    assert.match(replBackRs.stdout, /sandbox\s*:\s*AKTIF/, 'Preferensi sandbox=true di config.json harus tetap diingat antar sesi');

    const stripAnsi = (s) =>
      s
        .replace(/\x1b\[[0-9;]*[Hf]/g, ' ')
        .replace(/\x1b\[[0-9;?]*[A-Za-z]/g, '');

    // 7a. Real PTY TUI test (`script` 30x100): Welcome Hero + popup `/` + Tab/Enter + chat streaming + /quit
    const ptyRun = await runChild(
      'bash',
      [
        '-c',
        `{ sleep 0.35; printf "/"; sleep 0.3; printf "he\\r"; sleep 0.4; printf "halo-pty\\r"; sleep 0.6; printf "/q\\r"; } | script -q /dev/null bash -c 'stty rows 30 cols 100 2>/dev/null; exec "$@"' _ "${RS_BIN}" ${baseArgs.join(' ')}`,
      ],
      { cwd: proj, env },
    );
    assert.equal(ptyRun.status, 0, `PTY stderr: ${ptyRun.stderr}`);
    const ptyPlain = stripAnsi(ptyRun.stdout);
    assert.match(ptyPlain, /ferox v\d+\.\d+\.\d+/, 'Top bar TUI ratatui harus me-render');
    assert.match(ptyPlain, /Status\s+Lingkungan/, 'Welcome Hero Dashboard harus tampil saat awal');
    assert.match(ptyPlain, /\/\s*Perintah/, 'Popup slash command harus muncul otomatis saat mengetik /');
    assert.match(ptyPlain, /Tab\s+lengkapi/, 'Hint navigasi popup slash command harus tampil');
    assert.match(ptyPlain, /\/checkpoints/, 'Output /help yang dipilih dari popup /he harus tampil');
    assert.match(ptyPlain, /Menyiapkan konteks|Menulis jawaban/, 'Live ActivityPanel harus tampil di PTY');
    assert.match(ptyPlain, /echo\(\d+\):\s+halo-pty/, 'Jawaban streaming di TUI ratatui harus tampil');
    assert.match(ptyPlain, /Sesi tersimpan/, 'Saat /q di TUI, info sesi tersimpan harus tampil di terminal utama');
    assert.match(ptyPlain, /ferox --resume \d{8}-\d{6}-[a-z0-9]+/, 'Saat /q di TUI, perintah ferox --resume <id> harus tampil');

    // 7b. Real PTY TUI exit via Ctrl+C (0x03)
    const ptyCtrlC = await runChild(
      'bash',
      [
        '-c',
        `{ sleep 0.3; printf "\\003"; } | script -q /dev/null bash -c 'stty rows 30 cols 100 2>/dev/null; exec "$@"' _ "${RS_BIN}" ${baseArgs.join(' ')}`,
      ],
      { cwd: proj, env },
    );
    assert.equal(ptyCtrlC.status, 0, `PTY Ctrl+C stderr: ${ptyCtrlC.stderr}`);

    // 7c. Real PTY TUI Esc interrupt saat agent sedang streaming (10s stream harus putus seketika & lanjut chat)
    const tEsc0 = Date.now();
    const ptyEsc = await runChild(
      'bash',
      [
        '-c',
        `{ sleep 0.35; printf "slow-stream\\r"; sleep 0.45; printf "\\033"; sleep 0.4; printf "lanjut-setelah-esc\\r"; sleep 0.5; printf "/q\\r"; } | script -q /dev/null bash -c 'stty rows 30 cols 100 2>/dev/null; exec "$@"' _ "${RS_BIN}" ${baseArgs.join(' ')}`,
      ],
      { cwd: proj, env },
    );
    const escElapsed = Date.now() - tEsc0;
    assert.equal(ptyEsc.status, 0, `PTY Esc stderr: ${ptyEsc.stderr}`);
    assert.ok(escElapsed < 6000, `Esc harus langsung memutus stream 10s, tapi butuh ${escElapsed}ms`);
    const ptyEscPlain = stripAnsi(ptyEsc.stdout);
    assert.match(ptyEscPlain, /Dihentikan\s+\(Esc\)|Proses\s+dihentikan/, 'TUI harus menampilkan notifikasi penghentian Esc');
    assert.match(ptyEscPlain, /echo\(\d+\):\s+lanjut-setelah-esc/, 'Setelah Esc, sesi tetap utuh dan bisa lanjut chat');

    // 7d. Real PTY TUI maturity features: @file popup, bracketed paste multi-baris, copy-paste paragraf panjang, & /mouse toggle
    writeFileSync(path.join(proj, 'README_TEST.md'), 'hello workspace\n');
    const longLinePaste = 'paragraf sangat panjang sekali ' + 'uji-tempel-utuh-'.repeat(6) + 'akhir-terbaca';
    const ptyMature = await runChild(
      'bash',
      [
        '-c',
        `{ sleep 0.35; printf "@README"; sleep 0.3; printf "\\t"; sleep 0.25; printf "\\x1b[200~baris-satu\\nbaris-dua\\x1b[201~"; sleep 0.3; printf "\\r"; sleep 0.5; printf "\\x1b[200~${longLinePaste}\\x1b[201~"; sleep 0.3; printf "\\r"; sleep 0.5; printf "/mouse\\r"; sleep 0.3; printf "/subagents\\r"; sleep 0.25; printf "\\033"; sleep 0.2; printf "/resume\\r"; sleep 0.35; printf "\\033"; sleep 0.2; printf "/q\\r"; } | script -q /dev/null bash -c 'stty rows 30 cols 110 2>/dev/null; exec "$@"' _ "${RS_BIN}" ${baseArgs.join(' ')}`,
      ],
      { cwd: proj, env },
    );
    assert.equal(ptyMature.status, 0, `PTY Mature stderr: ${ptyMature.stderr}`);
    const ptyMaturePlain = stripAnsi(ptyMature.stdout);
    assert.match(ptyMaturePlain, /@\s*File\s+Workspace/, 'Popup @file autocomplete harus muncul saat mengetik @');
    assert.match(ptyMaturePlain, /2\s+baris/, 'Bracketed paste multi-baris harus membuka input multi-baris tanpa submit prematur');
    assert.match(ptyMaturePlain, /@README_TEST\.md/, 'Tab pada popup @file harus menyisipkan path file ke prompt');
    assert.match(ptyMaturePlain, /akhir-terbaca/, 'Paste teks panjang 1 baris wajib tetap terbaca sampai akhir tanpa terpotong');
    assert.match(ptyMaturePlain, /Mode\s+Seleksi\s+Terminal/, 'Perintah /mouse harus mengaktifkan mode seleksi terminal');
    assert.match(ptyMaturePlain, /Pantauan\s+Subagent\s+Live/, 'Perintah /subagents harus membuka overlay pantauan live subagent');
    assert.match(ptyMaturePlain, /Lanjutkan\s+Sesi/, 'Perintah /resume di TUI harus membuka picker sesi interaktif');

    // 8. Uji Setup Wizard (`--setup` dengan custom URL + live /models) → auto-load tanpa flag → `--reset` hapus total
    const setupHome = path.join(tmp, 'setup-home');
    const setupEnv = { PATH: process.env.PATH, HOME: setupHome, FEROX_HOME: setupHome, FEROX_NO_UPDATE_CHECK: '1' };
    const setupRes = await runChild(RS_BIN, ['--setup', '-p', 'halo-dari-setup'], {
      cwd: proj,
      env: setupEnv,
      input: `custom\nhttp://127.0.0.1:${port}/v1\nsk-test-secret\n1\n`,
    });
    assert.equal(setupRes.status, 0, `setup stderr: ${setupRes.stderr}`);
    assert.match(setupRes.stdout, /Setup selesai/);
    assert.match(setupRes.stdout, /echo\(\d+\): halo-dari-setup/);

    // Jalankan ulang tanpa flag --provider/--base-url/--model: harus membaca config.json hasil setup
    const afterSetup = await runChild(RS_BIN, ['-p', 'pakai-config-saved'], { cwd: proj, env: setupEnv });
    assert.equal(afterSetup.status, 0, afterSetup.stderr);
    assert.match(afterSetup.stdout, /echo\(\d+\): pakai-config-saved/);

    // Reset total via `--reset`: config.json harus terhapus dan tidak lagi bisa jalan tanpa setup
    const resetRes = await runChild(RS_BIN, ['--reset'], { cwd: proj, env: setupEnv });
    assert.equal(resetRes.status, 0, resetRes.stderr);
    assert.match(resetRes.stdout, /Reset total selesai/);
    const afterReset = await runChild(RS_BIN, ['-p', 'harus-gagal'], { cwd: proj, env: setupEnv });
    assert.notEqual(afterReset.status, 0);
    assert.match(afterReset.stderr, /--setup/);

    console.log(`PASS test_ferox_parity (${rsFiles.length} .rs files audited, 0 DDD violations, zero hardcode + setup/reset + 429 retry + config persist + PTY /, @file, paste, pickers, Esc verified)`);
  } finally {
    server.close();
  }
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
