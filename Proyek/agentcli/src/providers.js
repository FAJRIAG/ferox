/**
 * Registri preset provider.
 *
 * Cara implementasi "universal": semua provider dinormalisasi ke protokol
 * /chat/completions kompatibel OpenAI, tiap provider hanya perlu mendeklarasikan
 * tiga field:
 *   - baseURL      alamat dasar API
 *   - envKey       nama environment variable API key (layanan lokal = null, artinya tidak butuh key)
 *   - defaultModel model default di provider tersebut
 *
 * Menambah provider = menambah satu entri di objek ini, tanpa perubahan kode.
 */
export const PROVIDERS = {
  openai: {
    baseURL: 'https://api.openai.com/v1',
    envKey: 'OPENAI_API_KEY',
    defaultModel: 'gpt-4o-mini',
  },
  anthropic: {
    baseURL: 'https://api.anthropic.com/v1',
    envKey: 'ANTHROPIC_API_KEY',
    defaultModel: 'claude-sonnet-4-5',
    // Anthropic mendukung /v1/chat/completions (lapisan kompatibel OpenAI).
  },
  gemini: {
    baseURL: 'https://generativelanguage.googleapis.com/v1beta/openai',
    envKey: 'GEMINI_API_KEY',
    defaultModel: 'gemini-2.5-flash',
  },
  openrouter: {
    baseURL: 'https://openrouter.ai/api/v1',
    envKey: 'OPENROUTER_API_KEY',
    defaultModel: 'openai/gpt-4o-mini',
  },
  fajriag: {
    // Router milik proyek ini sendiri (domain .my.id lama sudah expired,
    // sekarang pakai .ai.id).
    baseURL: 'https://router.fajriag.ai.id/v1',
    envKey: 'OPENAI_API_KEY',
    defaultModel: 'tokenrouter/deepseek/deepseek-v4.1-flash-1017-free',
  },
  groq: {
    baseURL: 'https://api.groq.com/openai/v1',
    envKey: 'GROQ_API_KEY',
    defaultModel: 'llama-3.3-70b-versatile',
  },
  deepseek: {
    baseURL: 'https://api.deepseek.com/v1',
    envKey: 'DEEPSEEK_API_KEY',
    defaultModel: 'deepseek-chat',
  },
  ollama: {
    baseURL: 'http://localhost:11434/v1',
    envKey: null, // layanan lokal, tanpa key
    defaultModel: 'qwen2.5-coder:7b',
  },
  lmstudio: {
    baseURL: 'http://localhost:1234/v1',
    envKey: null,
    defaultModel: 'local-model',
  },
};

/**
 * Resolusi nama provider + opsi override menjadi objek config yang dibutuhkan LLMClient.
 *
 * Prioritas override (tinggi → rendah):
 *   apiKey  : opts.apiKey → environment variable
 *   baseURL : opts.baseURL → nilai preset (ganti router / gateway sendiri)
 *   model   : opts.model → default preset
 *
 * @param {string} name - nama provider (key di objek PROVIDERS)
 * @param {object} [opts]
 * @param {string} [opts.apiKey]  - API key eksplisit (--api-key)
 * @param {string} [opts.baseURL] - alamat API eksplisit (--base-url)
 * @param {string} [opts.model]   - ID model eksplisit (--model)
 * @returns {{name: string, baseURL: string, apiKey: string|null, model: string}}
 * @throws {Error} nama provider tidak ada (menyertakan daftar yang tersedia),
 *                 atau API key tidak ditemukan di environment variable
 */
export function resolveProvider(name, opts = {}) {
  const preset = PROVIDERS[name];
  if (!preset) {
    const known = Object.keys(PROVIDERS).join(', ');
    throw new Error(`Unknown provider "${name}". Known: ${known}`);
  }
  const apiKey = opts.apiKey ?? (preset.envKey ? process.env[preset.envKey] : null);
  if (preset.envKey && !apiKey) {
    throw new Error(`${preset.envKey} not set. export ${preset.envKey}=... or use --api-key`);
  }
  return {
    name,
    baseURL: opts.baseURL ?? preset.baseURL,
    apiKey,
    model: opts.model ?? preset.defaultModel,
  };
}
