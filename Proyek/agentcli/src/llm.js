/**
 * Klien LLM universal (protokol OpenAI Chat Completions).
 *
 * Inti implementasi "universal": tidak memakai SDK resmi mana pun,
 * langsung pakai fetch ke endpoint /chat/completions. Semua layanan yang
 * mengimplementasikan lapisan kompatibel OpenAI bisa langsung dipakai:
 *   OpenAI / lapisan kompatibel Anthropic / lapisan kompatibel OpenAI Gemini /
 *   OpenRouter / Groq / DeepSeek / Ollama / LM Studio / gateway buatan sendiri
 *
 * Keuntungan: satu protokol tool calling, satu format request,
 * ganti provider cukup ganti baseURL + key + model.
 * Konsekuensi: tidak mendukung fitur privat masing-masing provider.
 * Untuk skenario CLI agent, kemampuan chat + tools sudah cukup.
 */
import { estimateMessagesTokens } from './usage.js';

export class LLMClient {
  /**
   * @param {object} opts
   * @param {string} opts.baseURL - alamat dasar API (tanpa garis miring di akhir),
   *                                mis. https://api.openai.com/v1
   * @param {string|null} opts.apiKey - Bearer token; layanan lokal (Ollama dll)
   *                                    boleh null
   * @param {string} opts.model - ID model, mis. gpt-4o-mini atau tokenrouter/deepseek/...
   */
  constructor({ baseURL, apiKey, model }) {
    // Toleransi user menulis satu garis miring ekstra di config, seragam dibuang,
    // agar tidak terjadi //chat/completions saat concat
    this.baseURL = baseURL.replace(/\/$/, '');
    this.apiKey = apiKey;
    this.model = model;
    this.lastUsage = null;
  }

  /**
   * Susun request header.
   * apiKey null (layanan inferensi lokal) → header authorization tidak dikirim —
   * sebagian layanan lokal justru error kalau menerima header auth tak terduga.
   */
  headers() {
    const h = { 'content-type': 'application/json' };
    if (this.apiKey) h.authorization = `Bearer ${this.apiKey}`;
    return h;
  }

  /**
   * Kirim satu request chat dengan definisi tool.
   *
   * Mode dua arah:
   *   - Tanpa opts.onDelta → non-streaming: tunggu body penuh, parse JSON.
   *   - Dengan opts.onDelta → streaming SSE (body.stream=true): setiap delta
   *     content langsung diteruskan ke onDelta(text), cocok untuk efek "token
   *     mengalir" ala Gemini CLI. Tool-call delta diakumulasi per index.
   *
   * Catatan kelengkapan: ini adalah satu-satunya jalur request CLI saat ini,
   * mencakup chat + tool calling. Versi awal langsung pakai res.json(),
   * tetapi sebagian router (seperti lapisan agregasi OpenRouter, tokenrouter
   * buatan sendiri) menambahkan noise SSE di akhir body JSON
   * (mis. "data: [DONE]"), sehingga JSON.parse langsung gagal. Karena itu
   * logika parsing di bawah: cari titik awal dokumen JSON dulu, coba parse
   * keseluruhan, kalau gagal pakai pemindaian pencocokan tanda kurung untuk
   * menemukan posisi akhir objek top-level lalu parse ulang —
   * inilah "biaya wajib" dari kata "universal".
   *
   * @param {Array<object>} messages - riwayat percakapan format OpenAI
   * @param {Array<object>} [tools]  - definisi tool (TOOL_DEFS); array kosong atau
   *                                   tidak dikirim → field tools tidak disertakan
   * @param {object} [opts]
   * @param {Function} [opts.onDelta] - callback (textDelta) untuk streaming; ada → mode SSE
   * @returns {Promise<object>} objek message assistant { role, content, tool_calls? }
   * @throws {Error} HTTP bukan 2xx, respons bukan JSON, atau respons tanpa choices
   */
  async chat(messages, tools, { onDelta, onUsage } = {}) {
    const body = { model: this.model, messages, temperature: 0.4 };
    // Jangan kirim array tools kosong: sebagian lapisan kompatibel justru error
    // atau berubah perilaku saat melihat "tools": [].
    if (tools?.length) body.tools = tools;
    if (onDelta) body.stream = true;

    const res = await fetch(`${this.baseURL}/chat/completions`, {
      method: 'POST',
      headers: this.headers(),
      body: JSON.stringify(body),
    });

    if (!res.ok) {
      // Sertakan 500 karakter pertama body respons: detail error router
      // (terutama gateway agregasi) semuanya ada di body, hanya dari status code
      // tidak bisa tahu apakah key kadaluarsa, model tidak ada, atau upstream overload.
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
      emitUsage(usage, message);
      return message;
    }

    // ── Jalur streaming SSE ────────────────────────────────────────────────
    // Format: baris "data: {json}" dipisah newline, diakhiri "data: [DONE]".
    // Delta content langsung diteruskan ke onDelta; delta tool_calls diakumulasi
    // per index (field name/arguments datang terpotong-potong antar chunk).
    const decoder = new TextDecoder();
    let buf = '';
    const contentParts = [];
    const tcalls = [];
    let streamUsage = null;
    for await (const chunk of res.body) {
      buf += decoder.decode(chunk, { stream: true });
      let nl;
      while ((nl = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, nl).trim();
        buf = buf.slice(nl + 1);
        if (!line.startsWith('data:')) continue;
        const payload = line.slice(5).trim();
        if (!payload || payload === '[DONE]') continue;
        let evt;
        try { evt = JSON.parse(payload); } catch { continue; } // baris noise router: abaikan
        if (evt.usage) streamUsage = evt.usage;
        const delta = evt.choices?.[0]?.delta ?? {};
        if (delta.content) {
          contentParts.push(delta.content);
          onDelta(delta.content);
        }
        for (const d of delta.tool_calls ?? []) {
          const tc = (tcalls[d.index] ??= { id: '', type: 'function', function: { name: '', arguments: '' } });
          if (d.id) tc.id = d.id;
          if (d.function?.name) tc.function.name += d.function.name;
          if (d.function?.arguments) tc.function.arguments += d.function.arguments;
        }
      }
    }
    const msg = { role: 'assistant', content: contentParts.join('') || null };
    if (tcalls.length) msg.tool_calls = tcalls;
    emitUsage(streamUsage, msg);
    return msg;
  }

  /**
   * Parse body respons non-streaming menjadi `{ message, usage }`.
   */
  parseChatPayload(text) {
    // Sebagian router menambahkan noise SSE ("data: [DONE]") setelah JSON.
    // Strategi parsing: cari '{' pertama sebagai titik awal dokumen JSON,
    // abaikan apa pun di depannya.
    const start = text.indexOf('{');
    if (start < 0) throw new Error(`LLM API non-JSON response: ${text.slice(0, 300)}`);

    let data;
    try {
      // Jalur cepat: parse langsung keseluruhan. Kalau noise setelah titik awal
      // hanya whitespace, berhasil di sini.
      data = JSON.parse(text.slice(start));
    } catch {
      // Jalur lambat: ada noise non-whitespace di ekor. Pakai pemindaian pencocokan
      // tanda kurung untuk menemukan posisi akhir objek top-level.
      // State machine menangani tiga kasus: { } di dalam string tidak dihitung,
      // karakter escape dilewati, nested depth kembali nol = objek top-level selesai.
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
    return { message: data.choices[0].message, usage: data.usage ?? null };
  }

  /**
   * Parse body respons non-streaming menjadi message assistant (kompatibilitas lama).
   */
  parseChatResponse(text) {
    return this.parseChatPayload(text).message;
  }
}
