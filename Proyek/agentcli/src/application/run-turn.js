/**
 * Application Use Case — satu siklus giliran agent (`runTurn`).
 *
 * Sumber tunggal agent loop untuk REPL, TUI, dan Headless:
 *   1. Mulai rekaman checkpoint turn
 *   2. Push pesan user ke riwayat sesi
 *   3. Loop hingga `MAX_TOOL_ROUNDS`:
 *      - Panggil `client.chat(messages, tools, { onDelta, onUsage })`
 *      - Eksekusi setiap tool call melalui `executeTool` (dengan gate konfirmasi & hook snapshot)
 *      - Potong hasil tool pada 40k karakter agar konteks tidak meledak
 *   4. Auto-save sesi setelah turn selesai
 *   5. Bila terjadi error: `rollbackFailedTurn()` menjaga protokol OpenAI tetap valid
 *   6. `finally`: commit checkpoint bila ada file yang berubah
 */
import {
  rollbackFailedTurn,
  parseToolArguments,
  summarizeToolArgs,
} from '../domain/conversation/message.js';

export const MAX_TOOL_ROUNDS = 25;
const MAX_TOOL_RESULT_CHARS = 40_000;

/**
 * Jalankan satu giliran percakapan end-to-end.
 *
 * @param {import('./agent-session.js').AgentSession} session
 * @param {string} userText
 * @param {object} opts
 * @param {(question: string) => Promise<boolean>} opts.confirm
 * @param {boolean} [opts.stream=true]
 * @param {boolean} [opts.autoSave=true]
 * @param {import('../domain/ports.js').TurnObserver} [opts.observer={}]
 * @returns {Promise<{converged: boolean, rounds: number}>}
 */
export async function runTurn(session, userText, {
  confirm,
  stream = true,
  autoSave = true,
  observer = {},
} = {}) {
  const { messages, client, cwd } = session;
  session.checkpoints?.beginTurn(userText, messages.length);
  messages.push({ role: 'user', content: userText });

  try {
    for (let round = 0; round < MAX_TOOL_ROUNDS; round++) {
      const roundNo = round + 1;
      observer.onRoundStart?.({ round: roundNo, maxRounds: MAX_TOOL_ROUNDS });

      let streamedText = '';
      let reasoningText = '';
      const onDelta = stream
        ? (chunk) => {
            streamedText += chunk;
            observer.onDelta?.(chunk);
          }
        : undefined;
      const onReasoningDelta = (chunk) => {
        reasoningText += chunk;
        observer.onReasoningDelta?.(chunk);
      };
      const onToolCallDelta = (info) => {
        observer.onToolCallDelta?.(info);
      };
      const onUsage = (u) => {
        session.recordUsage(u);
        observer.onUsage?.(u);
      };

      const msg = await client.chat(messages, session.allTools(), {
        onDelta,
        onReasoningDelta,
        onToolCallDelta,
        onUsage,
      });
      messages.push(msg);
      observer.onAssistantMessage?.(msg, streamedText, reasoningText);

      const validCalls = (msg.tool_calls ?? []).filter((c) => c?.function?.name);
      if (!validCalls.length) {
        if (autoSave) session.save();
        return { converged: true, rounds: roundNo };
      }

      for (let ci = 0; ci < validCalls.length; ci++) {
        const call = validCalls[ci];
        if (!call.id) call.id = `call_${roundNo}_${ci}`;
        const name = call.function.name;
        const args = parseToolArguments(call.function.arguments);
        const summary = summarizeToolArgs(name, args);
        observer.onToolStart?.({ name, args, summary, round: roundNo });

        const t0 = Date.now();
        let result;
        let error = false;
        try {
          result = await session.ports.executeTool(name, args, {
            cwd,
            confirm,
            onBeforeWrite: (p) => session.checkpoints?.captureFile(p),
            onOutput: (chunk) => observer.onToolOutput?.({ name, chunk }),
            mcp: session.mcp,
            sandbox: session.sandbox,
          });
        } catch (err) {
          result = `ERROR: ${err.message}`;
          error = true;
        }
        const durationMs = Date.now() - t0;
        observer.onToolResult?.({ name, args, summary, result: String(result), error, durationMs });
        messages.push({
          role: 'tool',
          tool_call_id: call.id,
          content: String(result).slice(0, MAX_TOOL_RESULT_CHARS),
        });
      }
    }

    if (autoSave) session.save();
    observer.onMaxRounds?.(MAX_TOOL_ROUNDS);
    return { converged: false, rounds: MAX_TOOL_ROUNDS };
  } catch (err) {
    rollbackFailedTurn(messages);
    throw err;
  } finally {
    session.checkpoints?.commitTurn();
  }
}
