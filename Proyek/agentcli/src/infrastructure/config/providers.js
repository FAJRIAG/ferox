/**
 * Infrastructure Config — registri preset provider kompatibel OpenAI.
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
    envKey: null,
    defaultModel: 'qwen2.5-coder:7b',
  },
  lmstudio: {
    baseURL: 'http://localhost:1234/v1',
    envKey: null,
    defaultModel: 'local-model',
  },
};

/**
 * Resolusi nama provider + override CLI menjadi konfigurasi LLMPort.
 *
 * @param {string} name
 * @param {{apiKey?: string, baseURL?: string, model?: string}} [opts]
 * @returns {{name: string, baseURL: string, apiKey: string|null, model: string}}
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
