/**
 * Infrastructure Config — lokasi direktori konfigurasi & state lokal agentcli.
 *
 * Semua modul persistensi (skills, sesi, checkpoint, MCP) memakai satu akar:
 *   ~/.config/agentcli/ (bisa ditimpa lewat env `AGENTCLI_HOME` untuk isolasi test).
 */
import { existsSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export function configHome() {
  return process.env.AGENTCLI_HOME || os.homedir();
}

export function configDir() {
  return path.join(configHome(), '.config', 'agentcli');
}

export function sessionsDir() {
  return path.join(configDir(), 'sessions');
}

export function checkpointsDir() {
  return path.join(configDir(), 'checkpoints');
}

/**
 * Cari direktori root paket `agentcli` (lokasi `package.json` & `skills/`).
 * Aman dipakai baik dari modul ESM langsung maupun hasil bundle esbuild di kedalaman berapa pun.
 */
export function packageRoot(fromUrl = import.meta.url) {
  let dir = path.dirname(fileURLToPath(fromUrl));
  for (let i = 0; i < 6; i++) {
    if (existsSync(path.join(dir, 'package.json'))) return dir;
    const parent = path.dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }
  return dir;
}
