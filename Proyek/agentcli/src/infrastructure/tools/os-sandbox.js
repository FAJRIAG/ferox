/**
 * Infrastructure OS Sandbox — eksekusi shell terisolasi (macOS Seatbelt / Linux bwrap / fallback policy-only)
 * serta eksekusi shell standar (`execDirect`).
 */
import { execSync, execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, realpathSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { checkSandboxPolicy, sanitizedEnv } from '../../domain/policy/security.js';

let cachedBackend = null;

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

function sbStr(s) {
  return `"${String(s).replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"`;
}

function safeRealpath(p) {
  try { return realpathSync(p); } catch { return path.resolve(p); }
}

function sandboxTmpDir() {
  const dir = path.join(safeRealpath(os.tmpdir()), 'agentcli-sandbox-tmp');
  mkdirSync(dir, { recursive: true });
  return safeRealpath(dir);
}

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

export function execDirect(command, { cwd, timeout = 60_000, maxBuffer = 1024 * 1024 } = {}) {
  try {
    const out = execSync(command, {
      cwd,
      encoding: 'utf8',
      timeout,
      maxBuffer,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    return out || '(no output)';
  } catch (err) {
    const o = err.stdout || '';
    const e = err.stderr || '';
    return `exit ${err.status ?? '?'}\n${o}${e}`.trim() || String(err.message);
  }
}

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

export function formatSandboxStatus(enabled) {
  const backend = detectSandboxBackend();
  return [
    `sandbox run_bash: ${enabled ? 'AKTIF' : 'nonaktif'} (backend: ${backend})`,
    'perlindungan saat aktif: tulis file hanya di cwd, baca ~/.ssh|~/.aws|~/.gnupg ditolak, env rahasia dibersihkan',
    'ubah: /sandbox on | /sandbox off',
  ].join('\n');
}
