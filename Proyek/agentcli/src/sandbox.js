/**
 * Sandbox untuk `run_bash` (`--sandbox`, `AGENTCLI_SANDBOX=1`, `/sandbox on|off`).
 *
 * Lapisan perlindungan saat sandbox aktif:
 *   1. Sanitasi environment: membuang variabel sensitif (`*_API_KEY`, `*_SECRET`,
 *      `*_TOKEN`, `*_PASSWORD`, `AWS_*`, dll.) agar perintah tidak bisa mencuri key.
 *   2. Guard kebijakan perangkat lunak (lintas OS): menolak akses eksplisit ke
 *      direktori kredensial (`~/.ssh`, `~/.aws`, `~/.gnupg`, `/etc/shadow`) dan `sudo`.
 *   3. Isolasi tingkat OS:
 *      - macOS : `/usr/bin/sandbox-exec` (Seatbelt) — memblokir seluruh penulisan
 *                di luar `cwd` + tmp terisolasi, serta memblokir baca `~/.ssh`,
 *                `~/.aws`, `~/.gnupg`, `~/.netrc`.
 *      - Linux : `bwrap` (bubblewrap) bila terpasang — rootfs read-only, hanya
 *                `cwd` & tmp terisolasi yang writable.
 *      - Lainnya: fallback `policy-only` (sanitasi env + guard kebijakan).
 */
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, realpathSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

/** Pola nama env var rahasia yang wajib dibuang saat mode sandbox aktif. */
const SECRET_ENV_RE = /(API_KEY|SECRET|TOKEN|PASSWORD|PASSWD|PRIVATE_KEY|CREDENTIAL|AUTH_KEY|SESSION_KEY|^AWS_|^GH_|^GITHUB_|^NPM_|^OPENAI_|^ANTHROPIC_|^GEMINI_|^GROQ_|^DEEPSEEK_|^OPENROUTER_)/i;

/** Pola perintah yang ditolak oleh guard kebijakan lintas OS dalam mode sandbox. */
const SANDBOX_DENY_RE = /(^|[;&|\s])sudo\b|(~|\$HOME|\/Users\/[^/\s]+|\/home\/[^/\s]+)\/\.(ssh|aws|gnupg|netrc)\b|\/etc\/(shadow|sudoers)\b|\bid_(rsa|ed25519)\b/;

let cachedBackend = null;

/**
 * Deteksi backend sandbox OS yang tersedia.
 *
 * @returns {'macos-seatbelt'|'linux-bwrap'|'policy-only'}
 */
export function detectSandboxBackend() {
  if (cachedBackend) return cachedBackend;
  if (process.platform === 'darwin' && existsSync('/usr/bin/sandbox-exec')) {
    const probe = spawnSync('/usr/bin/sandbox-exec', ['-p', '(version 1)(allow default)', '/usr/bin/true'], {
      stdio: 'ignore',
    });
    if (probe.status === 0) {
      cachedBackend = 'macos-seatbelt';
      return cachedBackend;
    }
  }
  if (process.platform === 'linux') {
    const probe = spawnSync('which', ['bwrap'], { stdio: 'ignore' });
    if (probe.status === 0) {
      cachedBackend = 'linux-bwrap';
      return cachedBackend;
    }
  }
  cachedBackend = 'policy-only';
  return cachedBackend;
}

/**
 * Buat salinan environment tanpa variabel rahasia/kredensial.
 *
 * @param {NodeJS.ProcessEnv} [baseEnv=process.env]
 * @returns {Record<string, string>}
 */
export function sanitizedEnv(baseEnv = process.env) {
  const clean = {};
  for (const [k, v] of Object.entries(baseEnv)) {
    if (v === undefined) continue;
    if (SECRET_ENV_RE.test(k)) continue;
    clean[k] = v;
  }
  return clean;
}

/** Escape string untuk literal skema Seatbelt (`"..."`). */
function sbStr(s) {
  return `"${String(s).replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"`;
}

function safeRealpath(p) {
  try { return realpathSync(p); } catch { return path.resolve(p); }
}

/** Direktori sementara terisolasi khusus proses sandbox (bukan seluruh /tmp). */
function sandboxTmpDir() {
  const dir = path.join(safeRealpath(os.tmpdir()), 'agentcli-sandbox-tmp');
  mkdirSync(dir, { recursive: true });
  return safeRealpath(dir);
}

/**
 * Susun profil Seatbelt macOS: baca dibatasi (tolak kredensial), tulis HANYA
 * di dalam `cwd` dan `tmpDir` terisolasi.
 *
 * @param {string} cwd
 * @param {string} tmpDir
 * @returns {string}
 */
export function buildSeatbeltProfile(cwd, tmpDir) {
  const realCwd = safeRealpath(cwd);
  const realHome = safeRealpath(os.homedir());
  return [
    '(version 1)',
    '(allow default)',
    '(deny file-read*',
    `  (subpath ${sbStr(path.join(realHome, '.ssh'))})`,
    `  (subpath ${sbStr(path.join(realHome, '.aws'))})`,
    `  (subpath ${sbStr(path.join(realHome, '.gnupg'))})`,
    `  (literal ${sbStr(path.join(realHome, '.netrc'))}))`,
    '(deny file-write*)',
    '(allow file-write*',
    `  (subpath ${sbStr(realCwd)})`,
    `  (subpath ${sbStr(tmpDir)})`,
    '  (literal "/dev/null")',
    '  (literal "/dev/zero")',
    '  (literal "/dev/tty")',
    '  (literal "/dev/stdout")',
    '  (literal "/dev/stderr"))',
  ].join('\n');
}

/**
 * Validasi kebijakan perangkat lunak sebelum perintah dieksekusi di sandbox.
 *
 * @param {string} command
 * @returns {string|null} pesan alasan penolakan, atau null bila lolos
 */
export function checkSandboxPolicy(command) {
  const cmd = String(command ?? '');
  if (SANDBOX_DENY_RE.test(cmd)) {
    return 'SANDBOX BLOCKED: access to sensitive credential paths or sudo is not allowed in sandbox mode';
  }
  return null;
}

/**
 * Eksekusi perintah shell di dalam sandbox.
 *
 * @param {string} command
 * @param {object} opts
 * @param {string} opts.cwd
 * @param {number} [opts.timeout=60000]
 * @param {number} [opts.maxBuffer=1048576]
 * @returns {string} stdout+stderr atau pesan blokir sandbox
 */
export function execSandboxed(command, { cwd, timeout = 60_000, maxBuffer = 1024 * 1024 } = {}) {
  const blocked = checkSandboxPolicy(command);
  if (blocked) return blocked;

  const backend = detectSandboxBackend();
  const tmpDir = sandboxTmpDir();
  const env = { ...sanitizedEnv(process.env), TMPDIR: tmpDir };
  const execOpts = {
    cwd,
    env,
    encoding: 'utf8',
    timeout,
    maxBuffer,
    stdio: ['ignore', 'pipe', 'pipe'],
  };

  try {
    let out;
    if (backend === 'macos-seatbelt') {
      const profile = buildSeatbeltProfile(cwd, tmpDir);
      out = execFileSync('/usr/bin/sandbox-exec', ['-p', profile, '/bin/sh', '-c', command], execOpts);
    } else if (backend === 'linux-bwrap') {
      const realCwd = safeRealpath(cwd);
      out = execFileSync('bwrap', [
        '--ro-bind', '/', '/',
        '--bind', realCwd, realCwd,
        '--bind', tmpDir, tmpDir,
        '--dev', '/dev',
        '--proc', '/proc',
        '/bin/sh', '-c', command,
      ], execOpts);
    } else {
      out = execFileSync('/bin/sh', ['-c', command], execOpts);
    }
    return out || '(no output)';
  } catch (err) {
    const o = err.stdout || '';
    const e = err.stderr || '';
    return `exit ${err.status ?? '?'}\n${o}${e}`.trim() || String(err.message);
  }
}

/** Ringkasan status sandbox untuk perintah `/sandbox`. */
export function formatSandboxStatus(enabled) {
  const backend = detectSandboxBackend();
  return [
    `sandbox run_bash: ${enabled ? 'AKTIF' : 'nonaktif'} (backend: ${backend})`,
    'perlindungan saat aktif: tulis file hanya di cwd, baca ~/.ssh|~/.aws|~/.gnupg ditolak, env rahasia dibersihkan',
    'ubah: /sandbox on | /sandbox off',
  ].join('\n');
}
