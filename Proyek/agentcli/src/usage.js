/**
 * Pelacakan statistik token/biaya & pemadatan konteks (`/stats`, `/cost`, `/compact`).
 *
 * Prinsip:
 *   - Pakai angka `usage` resmi dari API bila provider mengirimkannya.
 *   - Bila provider tidak mengirim `usage` (atau streaming tanpa usage chunk),
 *     estimasi kasar ~4 karakter/token ditandai `estimated: true` agar user tahu.
 *   - Biaya hanya dihitung untuk keluarga model yang tarifnya diketahui; model
 *     tak dikenal menampilkan "n/a" (tidak mengarang angka palsu).
 */

/**
 * Tarif kasar USD per 1 juta token: [patternSubstring, inputPer1M, outputPer1M].
 * Urutan dari paling spesifik ke umum.
 */
const MODEL_RATES = [
  ['-free', 0, 0],
  [':free', 0, 0],
  ['gpt-4o-mini', 0.15, 0.60],
  ['gpt-4o', 2.50, 10.00],
  ['gpt-4.1-mini', 0.40, 1.60],
  ['gpt-4.1-nano', 0.10, 0.40],
  ['gpt-4.1', 2.00, 8.00],
  ['claude-opus', 15.00, 75.00],
  ['claude-sonnet', 3.00, 15.00],
  ['claude-haiku', 0.80, 4.00],
  ['gemini-2.5-pro', 1.25, 10.00],
  ['gemini-2.5-flash', 0.15, 0.60],
  ['deepseek-reasoner', 0.55, 2.19],
  ['deepseek-chat', 0.27, 1.10],
  ['llama-3.3-70b', 0.59, 0.79],
];

/**
 * Estimasi jumlah token dari satu string (~4 karakter per token).
 *
 * @param {string} text
 * @returns {number}
 */
export function estimateTextTokens(text) {
  if (!text) return 0;
  return Math.ceil(String(text).length / 4);
}

/**
 * Estimasi jumlah token seluruh array message OpenAI (termasuk tool_calls).
 *
 * @param {Array<object>} messages
 * @returns {number}
 */
export function estimateMessagesTokens(messages) {
  let total = 0;
  for (const m of messages ?? []) {
    total += 4; // overhead role/framing
    if (m.content) total += estimateTextTokens(m.content);
    if (m.tool_calls?.length) total += estimateTextTokens(JSON.stringify(m.tool_calls));
  }
  return total;
}

/**
 * Estimasi biaya USD untuk satu request, atau null jika tarif model tidak diketahui.
 *
 * @param {string} model
 * @param {number} promptTokens
 * @param {number} completionTokens
 * @returns {number|null}
 */
export function estimateCost(model, promptTokens, completionTokens) {
  const m = String(model ?? '').toLowerCase();
  for (const [pat, inp, out] of MODEL_RATES) {
    if (m.includes(pat)) {
      return (promptTokens * inp + completionTokens * out) / 1_000_000;
    }
  }
  return null;
}

/**
 * Format jumlah token ringkas (mis. 840, 1.4k, 12.3k).
 *
 * @param {number} n
 * @returns {string}
 */
export function formatTokenCount(n) {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(2)}M`;
  if (n >= 1000) return `${(n / 1000).toFixed(1)}k`;
  return String(Math.round(n));
}

/** Format biaya USD ringkas. */
function formatUsd(usd) {
  if (usd === 0) return '$0.00';
  if (usd < 0.0001) return '<$0.0001';
  if (usd < 0.01) return `$${usd.toFixed(4)}`;
  return `$${usd.toFixed(3)}`;
}

/**
 * Pelacak akumulasi token & biaya selama satu sesi aktif.
 */
export class UsageTracker {
  constructor() {
    this.reset();
  }

  reset() {
    this.requests = 0;
    this.promptTokens = 0;
    this.completionTokens = 0;
    this.totalTokens = 0;
    this.costUsd = 0;
    this.hasCost = false;
    this.hasEstimated = false;
  }

  /**
   * Catat penggunaan dari satu panggilan chat().
   *
   * @param {{promptTokens: number, completionTokens: number, totalTokens?: number, estimated?: boolean}} usage
   * @param {string} model
   */
  record(usage, model) {
    if (!usage) return;
    const p = Number(usage.promptTokens) || 0;
    const c = Number(usage.completionTokens) || 0;
    const t = Number(usage.totalTokens) || (p + c);
    this.requests += 1;
    this.promptTokens += p;
    this.completionTokens += c;
    this.totalTokens += t;
    if (usage.estimated) this.hasEstimated = true;
    const cost = estimateCost(model, p, c);
    if (cost !== null) {
      this.costUsd += cost;
      this.hasCost = true;
    }
  }

  /**
   * Ringkasan teks multi-baris untuk perintah `/stats` dan `/cost`.
   *
   * @param {Array<object>} messages
   * @param {string} model
   * @returns {string}
   */
  formatSummary(messages, model) {
    const ctxTokens = estimateMessagesTokens(messages);
    const estMark = this.hasEstimated ? ' (estimasi)' : '';
    const costStr = this.hasCost
      ? formatUsd(this.costUsd)
      : (this.requests === 0 ? '$0.00' : 'tidak diketahui (model kustom)');
    return [
      `model        : ${model}`,
      `request      : ${this.requests}`,
      `token masuk  : ${formatTokenCount(this.promptTokens)} (${this.promptTokens})${estMark}`,
      `token keluar : ${formatTokenCount(this.completionTokens)} (${this.completionTokens})${estMark}`,
      `total token  : ${formatTokenCount(this.totalTokens)} (${this.totalTokens})${estMark}`,
      `konteks aktif: ~${formatTokenCount(ctxTokens)} tok (${messages.length} pesan)`,
      `estimasi $   : ${costStr}`,
    ].join('\n');
  }

  /**
   * Ringkasan satu baris untuk footer TUI.
   *
   * @param {Array<object>} messages
   * @returns {string}
   */
  formatFooter(messages) {
    const tok = this.totalTokens > 0
      ? `${this.hasEstimated ? '~' : ''}${formatTokenCount(this.totalTokens)} tok`
      : `~${formatTokenCount(estimateMessagesTokens(messages))} ctx`;
    return this.hasCost ? `${tok} · ${formatUsd(this.costUsd)}` : tok;
  }
}

/**
 * Padatkan riwayat percakapan lama menjadi ringkasan tunggal dengan bantuan LLM,
 * sambil mempertahankan system prompt dan `keepTurns` giliran user terakhir
 * (beserta pasangan tool_calls/tool di dalamnya) tetap utuh.
 *
 * Mutasi `messages` in-place jika berhasil.
 *
 * @param {object} client          - klien LLM (harus punya method chat)
 * @param {Array<object>} messages - array message protokol OpenAI (dimutasi in-place)
 * @param {object} [opts]
 * @param {string} [opts.instruction] - fokus khusus dari user (mis. `/compact fokus ke auth`)
 * @param {number} [opts.keepTurns=2] - jumlah giliran user terakhir yang dibiarkan utuh
 * @param {Function} [opts.onUsage]   - callback usage untuk panggilan ringkasan
 * @returns {Promise<{compacted: boolean, reason?: string, beforeCount?: number, afterCount?: number, beforeTokens?: number, afterTokens?: number, summary?: string}>}
 */
export async function compactMessages(client, messages, { instruction = '', keepTurns = 2, onUsage } = {}) {
  const userIndices = [];
  for (let i = 1; i < messages.length; i++) {
    if (messages[i].role === 'user') userIndices.push(i);
  }
  if (userIndices.length <= keepTurns || messages.length <= 4) {
    return { compacted: false, reason: 'riwayat masih pendek, belum perlu dipadatkan' };
  }

  const splitIdx = userIndices[userIndices.length - keepTurns];
  const head = messages[0];
  const oldMsgs = messages.slice(1, splitIdx);
  const tail = messages.slice(splitIdx);
  if (!oldMsgs.length) {
    return { compacted: false, reason: 'tidak ada giliran lama untuk dipadatkan' };
  }

  // Serialisasi percakapan lama secara ringkas agar muat saat dikirim untuk diringkas.
  const transcript = oldMsgs.map((m) => {
    if (m.role === 'tool') return `[tool]: ${String(m.content ?? '').slice(0, 500)}`;
    const tools = m.tool_calls?.length
      ? ` [calls: ${m.tool_calls.map((t) => t.function?.name).join(', ')}]`
      : '';
    return `[${m.role}]${tools}: ${String(m.content ?? '').slice(0, 1500)}`;
  }).join('\n');

  const focus = instruction ? `\nSpecial focus requested by user: ${instruction}` : '';
  const summaryPrompt = [
    {
      role: 'system',
      content:
        'You summarize coding agent conversations concisely so work can continue seamlessly. ' +
        'Preserve: key goals, decisions, modified file paths, errors found, and pending tasks. ' +
        'Use terse bullet points. Never invent details.',
    },
    {
      role: 'user',
      content: `Summarize this earlier conversation:${focus}\n\n${transcript}`,
    },
  ];

  const beforeCount = messages.length;
  const beforeTokens = estimateMessagesTokens(messages);

  const msg = await client.chat(summaryPrompt, undefined, { onUsage });
  const summary = String(msg?.content ?? '').trim();
  if (!summary) {
    return { compacted: false, reason: 'model mengembalikan ringkasan kosong' };
  }

  const compactedArr = [
    head,
    { role: 'user', content: `[Ringkasan percakapan sebelumnya]\n${summary}` },
    { role: 'assistant', content: 'Dipahami. Konteks sebelumnya sudah diringkas, saya lanjutkan.' },
    ...tail,
  ];
  messages.splice(0, messages.length, ...compactedArr);

  return {
    compacted: true,
    beforeCount,
    afterCount: messages.length,
    beforeTokens,
    afterTokens: estimateMessagesTokens(messages),
    summary,
  };
}
