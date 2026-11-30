/**
 * Domain Policy — seluruh aturan keamanan murni (risiko command, kebijakan sandbox,
 * sanitasi env rahasia, dan validasi URL / anti-SSRF).
 *
 * 100% murni: mudah diuji unit tanpa menyentuh OS atau jaringan.
 */

/** Pola perintah shell berisiko tinggi yang mewajibkan konfirmasi eksplisit. */
export const RISKY_COMMAND_RE =
  /\brm\s+-[rf]|mkfs|dd\s+if=|shutdown|reboot|:\(\)\{|chmod\s+-R\s+777\s+\/|git\s+push\s+--force|git\s+reset\s+--hard|git\s+clean\s+-[a-z]*f|\bsudo\b|curl[^|]*\|\s*(ba)?sh/;

/** Pola nama environment variable sensitif yang disaring saat mode sandbox aktif. */
const SECRET_ENV_RE =
  /(API_KEY|SECRET|TOKEN|PASSWORD|PASSWD|PRIVATE_KEY|CREDENTIAL|AUTH_KEY|SESSION_KEY|^AWS_|^GH_|^GITHUB_|^NPM_|^OPENAI_|^ANTHROPIC_|^GEMINI_|^GROQ_|^DEEPSEEK_|^OPENROUTER_)/i;

/** Pola perintah yang dilarang secara eksplisit dalam mode sandbox lintas OS. */
const SANDBOX_DENY_RE =
  /(^|[;&|\s])sudo\b|(~|\$HOME|\/Users\/[^/\s]+|\/home\/[^/\s]+)\/\.(ssh|aws|gnupg|netrc)\b|\/etc\/(shadow|sudoers)\b|\bid_(rsa|ed25519)\b/;

/** Cek apakah sebuah perintah shell termasuk kategori berisiko tinggi. */
export function isRiskyCommand(command) {
  return RISKY_COMMAND_RE.test(String(command ?? ''));
}

/**
 * Validasi kebijakan perangkat lunak untuk perintah dalam mode sandbox.
 *
 * @param {string} command
 * @returns {string|null} pesan penolakan, atau null jika diizinkan
 */
export function checkSandboxPolicy(command) {
  if (SANDBOX_DENY_RE.test(String(command ?? ''))) {
    return 'SANDBOX BLOCKED: access to sensitive credential paths or sudo is not allowed in sandbox mode';
  }
  return null;
}

/**
 * Buat salinan objek env tanpa variabel rahasia/kredensial.
 *
 * @param {Record<string, string|undefined>} [baseEnv={}]
 * @returns {Record<string, string>}
 */
export function sanitizedEnv(baseEnv = {}) {
  const clean = {};
  for (const [k, v] of Object.entries(baseEnv)) {
    if (v === undefined) continue;
    if (SECRET_ENV_RE.test(k)) continue;
    clean[k] = v;
  }
  return clean;
}

/** Cek apakah hostname mengarah ke loopback, jaringan privat RFC1918, atau link-local. */
export function isPrivateHost(hostname) {
  const h = String(hostname ?? '').toLowerCase().replace(/^\[|\]$/g, '');
  if (!h) return true;
  if (h === 'localhost' || h.endsWith('.localhost') || h.endsWith('.local') || h === '0.0.0.0') return true;
  if (h.includes(':')) {
    if (h === '::1' || h === '::' || h.startsWith('fe80:') || h.startsWith('fc') || h.startsWith('fd') || h.startsWith('::ffff:')) {
      return true;
    }
  }
  if (/^(0x[0-9a-f]+|\d+)$/i.test(h)) return true;
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(h);
  if (m) {
    const [a, b] = [Number(m[1]), Number(m[2])];
    if (a === 0 || a === 10 || a === 127) return true;
    if (a === 169 && b === 254) return true;
    if (a === 192 && b === 168) return true;
    if (a === 172 && b >= 16 && b <= 31) return true;
    if (a === 100 && b >= 64 && b <= 127) return true;
  }
  return false;
}

/**
 * Validasi URL publik (hanya http/https + blokir host privat kecuali allowPrivate=true).
 *
 * @param {string} rawUrl
 * @param {object} [opts]
 * @param {boolean} [opts.allowPrivate=false]
 * @returns {URL}
 */
export function validateUrl(rawUrl, { allowPrivate = false } = {}) {
  let u;
  try {
    u = new URL(String(rawUrl ?? '').trim());
  } catch {
    throw new Error(`Invalid URL: ${rawUrl}`);
  }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') {
    throw new Error(`Unsupported URL protocol: ${u.protocol} (only http/https allowed)`);
  }
  if (!allowPrivate && isPrivateHost(u.hostname)) {
    throw new Error(`Blocked private/loopback host: ${u.hostname}`);
  }
  return u;
}
