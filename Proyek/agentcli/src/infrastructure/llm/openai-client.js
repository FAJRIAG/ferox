/**
 * Infrastructure LLM Adapter — klien universal protokol OpenAI Chat Completions
 * (non-streaming JSON toleran noise + streaming SSE + listing `/models`).
 *
 * Mengimplementasikan `LLMPort` dari `domain/ports.js`.
 */
import { estimateMessagesTokens } from '../../domain/conversation/usage.js';

const MAX_MODEL_LIST = 30;

export class LLMClient {
  constructor({ baseURL, apiKey, model }) {
    this.baseURL = baseURL.replace(/\/$/, '');
    this.apiKey = apiKey;
    this.model = model;
    this.lastUsage = null;
  }

  headers() {
    const h = { 'content-type': 'application/json' };
    if (this.apiKey) h.authorization = `Bearer ${this.apiKey}`;
    return h;
  }

  async chat(messages, tools, { onDelta, onReasoningDelta, onToolCallDelta, onUsage } = {}) {
    const body = { model: this.model, messages, temperature: 0.4 };
    if (tools?.length) body.tools = tools;
    if (onDelta) body.stream = true;

    const res = await fetch(`${this.baseURL}/chat/completions`, {
      method: 'POST',
      headers: this.headers(),
      body: JSON.stringify(body),
    });

    if (!res.ok) {
      const text = await res.text();
      throw new Error(`LLM API ${res.status}: ${text.slice(0, 500)}`);
    }

    const emitUsage = (rawUsage, msg) => {
      let usage;
      if (rawUsage && (rawUsage.prompt_tokens != null || rawUsage.completion_tokens != null)) {
        const p = rawUsage.prompt_tokens ?? 0;
        const c = rawUsage.completion_tokens ?? 0;
        usage = { promptTokens: p, completionTokens: c, totalTokens: rawUsage.total_tokens ?? (p + c), estimated: false };
      } else {
        const p = estimateMessagesTokens(messages);
        const c = estimateMessagesTokens([msg]);
        usage = { promptTokens: p, completionTokens: c, totalTokens: p + c, estimated: true };
      }
      this.lastUsage = usage;
      onUsage?.(usage);
    };

    if (!onDelta) {
      const { message, usage } = this.parseChatPayload(await res.text());
      const reasoning = message?.reasoning_content ?? message?.reasoning;
      if (reasoning) onReasoningDelta?.(String(reasoning));
      emitUsage(usage, message);
      return message;
    }

    const decoder = new TextDecoder();
    let buf = '';
    const contentParts = [];
    const tcalls = [];
    let streamUsage = null;

    const processLine = (rawLine) => {
      const line = rawLine.trim();
      if (!line.startsWith('data:')) return;
      const payload = line.slice(5).trim();
      if (!payload || payload === '[DONE]') return;
      let evt;
      try { evt = JSON.parse(payload); } catch { return; }
      if (evt.error) {
        throw new Error(`LLM API stream error: ${evt.error.message || JSON.stringify(evt.error)}`);
      }
      if (evt.usage) streamUsage = evt.usage;
      const delta = evt.choices?.[0]?.delta ?? {};
      const reasoning = delta.reasoning_content ?? delta.reasoning;
      if (reasoning) {
        onReasoningDelta?.(String(reasoning));
      }
      if (delta.content) {
        contentParts.push(delta.content);
        onDelta(delta.content);
      }
      for (const d of delta.tool_calls ?? []) {
        const idx = Number.isInteger(d.index) ? d.index : tcalls.length;
        const tc = (tcalls[idx] ??= { id: '', type: 'function', function: { name: '', arguments: '' } });
        if (d.id) tc.id = d.id;
        if (d.function?.name) tc.function.name += d.function.name;
        if (d.function?.arguments) tc.function.arguments += d.function.arguments;
        if (tc.function.name) {
          onToolCallDelta?.({ index: idx, name: tc.function.name, argBytes: tc.function.arguments.length });
        }
      }
    };

    for await (const chunk of res.body) {
      buf += decoder.decode(chunk, { stream: true });
      let nl;
      while ((nl = buf.indexOf('\n')) >= 0) {
        processLine(buf.slice(0, nl));
        buf = buf.slice(nl + 1);
      }
    }
    buf += decoder.decode();
    if (buf.trim()) processLine(buf);

    const msg = { role: 'assistant', content: contentParts.join('') || null };
    const compactCalls = tcalls.filter((tc) => tc && tc.function?.name);
    if (compactCalls.length) msg.tool_calls = compactCalls;
    emitUsage(streamUsage, msg);
    return msg;
  }

  parseChatPayload(text) {
    const start = text.indexOf('{');
    if (start < 0) throw new Error(`LLM API non-JSON response: ${text.slice(0, 300)}`);

    let data;
    try {
      data = JSON.parse(text.slice(start));
    } catch {
      let depth = 0, end = -1, inStr = false, esc = false;
      for (let i = start; i < text.length; i++) {
        const c = text[i];
        if (esc) { esc = false; continue; }
        if (c === '\\') { esc = true; continue; }
        if (c === '"') inStr = !inStr;
        else if (!inStr && c === '{') depth++;
        else if (!inStr && c === '}') { depth--; if (depth === 0) { end = i + 1; break; } }
      }
      if (end < 0) throw new Error(`LLM API unparseable response: ${text.slice(0, 300)}`);
      data = JSON.parse(text.slice(start, end));
    }
    if (data?.error) {
      throw new Error(`LLM API error: ${data.error.message || JSON.stringify(data.error)}`);
    }
    const message = data?.choices?.[0]?.message;
    if (!message) {
      throw new Error(`LLM API response missing choices: ${text.slice(0, 300)}`);
    }
    return { message, usage: data.usage ?? null };
  }

  parseChatResponse(text) {
    return this.parseChatPayload(text).message;
  }
}

/**
 * Ambil daftar model dari endpoint `/models` provider.
 *
 * @param {object} client
 * @param {string} [filter]
 * @returns {Promise<string[]>}
 */
export async function fetchModels(client, filter) {
  const res = await fetch(`${client.baseURL}/models`, {
    headers: client.headers?.() ?? { 'content-type': 'application/json' },
  });
  if (!res.ok) {
    throw new Error(`GET /models ${res.status}: (provider mungkin tidak mendukung listing model)`);
  }
  const data = await res.json();
  const items = Array.isArray(data) ? data : data.data;
  if (!Array.isArray(items)) throw new Error('Unexpected /models response shape');

  let ids = items.map((m) => m.id).filter(Boolean);
  if (filter) {
    const f = filter.toLowerCase();
    ids = ids.filter((id) => id.toLowerCase().includes(f));
  }
  return [...new Set(ids)].sort().slice(0, MAX_MODEL_LIST);
}

/** Mutasi ID model pada klien aktif. */
export function switchModel(client, model) {
  client.model = model;
}
