/**
 * Domain Conversation — aturan murni terkait pesan percakapan protokol OpenAI.
 *
 * Tidak menyentuh filesystem, jaringan, maupun UI.
 */

/**
 * Jaga validitas protokol OpenAI setelah terjadi error di tengah giliran:
 * buang seluruh ekor turn yang menggantung (user + assistant tool_calls parsial
 * + hasil tool yang belum lengkap).
 *
 * @param {Array<object>} messages - array percakapan (dimutasi in-place)
 */
export function rollbackFailedTurn(messages) {
  while (messages.length > 1 && messages.at(-1).role !== 'user') messages.pop();
  if (messages.length > 1 && messages.at(-1)?.role === 'user') messages.pop();
}

/**
 * Ringkas argumen utama sebuah tool call untuk ditampilkan di log / UI.
 *
 * @param {string} name
 * @param {object} [args]
 * @returns {string}
 */
export function summarizeToolArgs(name, args = {}) {
  if (name === 'run_bash') return args.command ?? '';
  if (name === 'write_file' || name === 'edit_file') return args.path ?? '';
  if (name === 'skill') return args.name ?? '';
  if (name === 'web_fetch') return args.url ?? '';
  if (name === 'web_search') return args.query ?? '';
  return args.path ?? args.pattern ?? '';
}

/**
 * Parse string JSON arguments dari tool call secara defensif.
 *
 * @param {string} raw
 * @returns {object}
 */
export function parseToolArguments(raw) {
  try {
    const parsed = JSON.parse(raw || '{}');
    return parsed && typeof parsed === 'object' ? parsed : {};
  } catch {
    return {};
  }
}

/**
 * Konversi array message protokol OpenAI menjadi blok tampilan UI.
 * Dipakai saat `/resume`, `/compact`, atau `/undo` agar layar sinkron dengan state domain.
 *
 * @param {Array<object>} messages
 * @returns {Array<{kind: string, text?: string, name?: string, args?: object, result?: string, error?: boolean}>}
 */
export function messagesToBlocks(messages) {
  const blocks = [];
  const callById = new Map();
  for (const m of messages ?? []) {
    if (m.role === 'user' && m.content) {
      blocks.push({ kind: 'user', text: String(m.content) });
    } else if (m.role === 'assistant') {
      if (m.content) blocks.push({ kind: 'assistant', text: String(m.content) });
      for (const tc of m.tool_calls ?? []) {
        const args = parseToolArguments(tc.function?.arguments);
        callById.set(tc.id, { name: tc.function?.name ?? 'tool', args });
      }
    } else if (m.role === 'tool') {
      const meta = callById.get(m.tool_call_id) ?? { name: 'tool', args: {} };
      const text = String(m.content ?? '');
      blocks.push({
        kind: 'tool',
        name: meta.name,
        args: meta.args,
        result: text,
        error: text.startsWith('ERROR:'),
      });
    }
  }
  return blocks;
}

/**
 * Hitung jumlah giliran user dalam riwayat percakapan.
 *
 * @param {Array<object>} messages
 * @returns {number}
 */
export function countUserTurns(messages) {
  return (messages ?? []).filter((m) => m.role === 'user').length;
}
