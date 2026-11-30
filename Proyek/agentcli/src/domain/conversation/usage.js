/**
 * Domain Usage — kalkulasi token, estimasi biaya, dan pelacak akumulasi sesi.
 *
 * Lapisan domain murni: tidak melakukan network call atau I/O.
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

/** Estimasi jumlah token dari satu string (~4 karakter per token). */
export function estimateTextTokens(text) {
  if (!text) return 0;
  return Math.ceil(String(text).length / 4);
}

/** Estimasi jumlah token seluruh array message OpenAI (termasuk tool_calls). */
export function estimateMessagesTokens(messages) {
  let total = 0;
  for (const m of messages ?? []) {
    total += 4;
    if (m.content) total += estimateTextTokens(m.content);
    if (m.tool_calls?.length) total += estimateTextTokens(JSON.stringify(m.tool_calls));
  }
  return total;
}

/** Estimasi biaya USD untuk satu request, atau null jika tarif model tidak diketahui. */
export function estimateCost(model, promptTokens, completionTokens) {
  const m = String(model ?? '').toLowerCase();
  for (const [pat, inp, out] of MODEL_RATES) {
    if (m.includes(pat)) {
      return (promptTokens * inp + completionTokens * out) / 1_000_000;
    }
  }
  return null;
}

/** Format jumlah token ringkas (mis. 840, 1.4k, 12.3k). */
export function formatTokenCount(n) {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(2)}M`;
  if (n >= 1000) return `${(n / 1000).toFixed(1)}k`;
  return String(Math.round(n));
}

function formatUsd(usd) {
  if (usd === 0) return '$0.00';
  if (usd < 0.0001) return '<$0.0001';
  if (usd < 0.01) return `$${usd.toFixed(4)}`;
  return `$${usd.toFixed(3)}`;
}

/** Entity pelacak akumulasi token & biaya selama satu sesi aktif. */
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

  formatFooter(messages) {
    const tok = this.totalTokens > 0
      ? `${this.hasEstimated ? '~' : ''}${formatTokenCount(this.totalTokens)} tok`
      : `~${formatTokenCount(estimateMessagesTokens(messages))} ctx`;
    return this.hasCost ? `${tok} · ${formatUsd(this.costUsd)}` : tok;
  }
}
