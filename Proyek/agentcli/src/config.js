/**
 * Lokasi konfigurasi & state agentcli.
 *
 * Semua modul (skills, sesi, MCP) memakai satu akar yang sama:
 *   ~/.config/agentcli/
 *
 * `AGENTCLI_HOME` menimpa home directory. Dipakai test suite (dan siapa pun
 * yang ingin konfigurasi terisolasi) supaya tidak menyentuh config user asli.
 */
import os from 'node:os';
import path from 'node:path';

/**
 * Home efektif: AGENTCLI_HOME kalau diset, selain itu home user.
 *
 * @returns {string} direktori home yang dipakai untuk konfigurasi
 */
export function configHome() {
  return process.env.AGENTCLI_HOME || os.homedir();
}

/**
 * Akar konfigurasi agentcli.
 *
 * @returns {string} path absolut ke ~/.config/agentcli (atau padanannya)
 */
export function configDir() {
  return path.join(configHome(), '.config', 'agentcli');
}
