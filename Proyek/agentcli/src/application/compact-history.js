/**
 * Application Use Case — pemadatan riwayat percakapan lama (`/compact`).
 *
 * Mempertahankan system prompt dan `keepTurns` giliran user terakhir (beserta
 * pasangan tool_calls/tool di dalamnya) tetap utuh, lalu meringkas bagian lama lewat LLM.
 */
import { estimateMessagesTokens } from '../domain/conversation/usage.js';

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
