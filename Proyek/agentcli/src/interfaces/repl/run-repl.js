/**
 * Interface REPL — delivery adapter teks murni berbasis `node:readline/promises`.
 *
 * Seluruh logika agent loop & slash command didelegasikan ke lapisan `application/`
 * (`AgentSession`, `runTurn`, `dispatchSlashCommand`).
 */
import readline from 'node:readline/promises';
import { runTurn } from '../../application/run-turn.js';
import { dispatchSlashCommand } from '../../application/slash-commands.js';
import { fetchModels, switchModel } from '../../infrastructure/llm/openai-client.js';
import { McpManager } from '../../infrastructure/mcp/stdio-mcp-manager.js';
import { createAgentSession } from '../cli/container.js';

const dim = (s) => `\x1b[2m${s}\x1b[0m`;
const cyan = (s) => `\x1b[36m${s}\x1b[0m`;
const yellow = (s) => `\x1b[33m${s}\x1b[0m`;
const green = (s) => `\x1b[32m${s}\x1b[0m`;
const red = (s) => `\x1b[31m${s}\x1b[0m`;

function colorByTone(tone, text) {
  if (tone === 'success') return green(text);
  if (tone === 'warn') return yellow(text);
  if (tone === 'error') return red(text);
  return text;
}

/** Picker `/model` khusus REPL berbasis stdin bernomor. */
async function handleReplModel(client, ask, arg) {
  let models = [];
  try {
    models = await fetchModels(client, arg || undefined);
  } catch (err) {
    console.log(red(err.message));
    console.log(dim('ketik manual: /model <model-id>'));
    if (!arg) return;
  }

  if (arg && (models.includes(arg) || !models.length)) {
    switchModel(client, arg);
    console.log(green(`model diganti → ${arg}`));
    return;
  }
  if (!models.length) {
    console.log(yellow('tidak ada model yang cocok'));
    return;
  }

  console.log(dim(`model tersedia (filter: "${arg || 'semua'}", ${models.length} ditampilkan):`));
  models.forEach((m, i) => console.log(`  ${cyan(String(i + 1).padStart(2))}. ${m}`));

  const pick = await ask(yellow('pilih nomor (enter=batal, atau ketik model-id): '));
  const trimmed = (pick ?? '').trim();
  if (!trimmed) { console.log(dim('dibatalkan')); return; }

  const idx = Number.parseInt(trimmed, 10);
  const chosen = Number.isInteger(idx) && String(idx) === trimmed && idx >= 1 && idx <= models.length
    ? models[idx - 1]
    : trimmed;
  switchModel(client, chosen);
  console.log(green(`model diganti → ${chosen}`));
}

export async function runRepl(client, cwd, { noStream = false, resume = null, sandbox = false } = {}) {
  const rl = readline.createInterface({ input: process.stdin, output: process.stdout });
  let rlClosed = false;
  rl.once('close', () => { rlClosed = true; });
  rl.on('SIGINT', () => rl.close());
  const lines = rl[Symbol.asyncIterator]();

  const ask = async (q) => {
    if (!rlClosed) {
      rl.setPrompt(q);
      rl.prompt(true);
    }
    try {
      const { value, done } = await lines.next();
      return done ? null : value;
    } catch {
      return null;
    }
  };

  const mcp = await McpManager.create(cwd);
  const session = createAgentSession({ client, cwd, sandbox, mcp });

  if (resume) {
    const res = session.resume(resume);
    if (res.ok) console.log(green(`sesi dimuat: ${res.id} (${res.turns} turn)`));
    else console.log(yellow(`${res.reason} — mulai sesi baru`));
  }

  const confirm = (q) => ask(yellow(`\n? ${q} (y/N) `)).then((a) => /^y/i.test((a ?? '').trim()));

  console.log(dim(`agent ${client.model} @ ${client.baseURL} — cwd ${cwd}`));
  if (mcp.toolDefs().length) {
    console.log(dim(`mcp: ${mcp.clients.size} server aktif, ${mcp.toolDefs().length} tool`));
  }
  console.log(dim('type your request; /help commands, /clear reset, /exit quit\n'));

  try {
    for (;;) {
      const input = await ask(cyan('you> '));
      if (input === null) {
        console.log(dim('\nstdin ditutup'));
        return;
      }
      if (!input.trim()) continue;

      const cmd = await dispatchSlashCommand(session, input, { surface: 'repl' });
      if (cmd.handled) {
        if (cmd.action === 'exit') return;
        if (cmd.action === 'model') {
          await handleReplModel(client, ask, cmd.arg);
          continue;
        }
        if (cmd.action === 'resume-prompt') {
          console.log(cmd.output);
          if (!cmd.sessions?.length) continue;
          const pick = await ask(yellow('pilih nomor/id sesi (enter=batal): '));
          const ref = (pick ?? '').trim();
          if (!ref) { console.log(dim('dibatalkan')); continue; }
          const r = session.resume(ref);
          console.log(r.ok ? green(`sesi dimuat: ${r.id} (${r.turns} turn)`) : red(r.reason));
          continue;
        }
        if (cmd.output) console.log(colorByTone(cmd.tone, cmd.output));
        continue;
      }

      let streamed = false;
      let showedThinking = false;
      const announcedTools = new Set();
      let toolStreamedNewline = true;
      try {
        await runTurn(session, input, {
          confirm,
          stream: !noStream,
          observer: {
            onRoundStart({ round, maxRounds }) {
              showedThinking = false;
              announcedTools.clear();
              console.log(dim(`  … ronde ${round}/${maxRounds}: menghubungi model…`));
            },
            onReasoningDelta(chunk) {
              if (!showedThinking) {
                process.stdout.write(dim('  💭 '));
                showedThinking = true;
              }
              process.stdout.write(dim(chunk));
            },
            onToolCallDelta({ index, name, argBytes }) {
              // Tunggu sampai argBytes > 0 agar nama tool yang datang terpecah antar chunk SSE sudah lengkap.
              if (argBytes > 0 && !announcedTools.has(index)) {
                if (showedThinking) { process.stdout.write('\n'); showedThinking = false; }
                announcedTools.add(index);
                console.log(dim(`  … menyiapkan tool: ${name}`));
              }
            },
            onDelta(t) {
              if (showedThinking) { process.stdout.write('\n'); showedThinking = false; }
              if (!streamed) { process.stdout.write(green('agent> ')); streamed = true; }
              process.stdout.write(t);
            },
            onAssistantMessage(msg) {
              if (showedThinking) { process.stdout.write('\n'); showedThinking = false; }
              if (streamed) {
                process.stdout.write('\n');
                streamed = false;
              } else if (msg.content) {
                process.stdout.write(green('agent> ') + msg.content + '\n');
              }
            },
            onToolStart({ name, summary }) {
              toolStreamedNewline = true;
              console.log(dim(`  ⚙ ${name} ${summary}`));
            },
            onToolOutput({ chunk }) {
              const text = String(chunk);
              if (text) {
                process.stdout.write(dim(text));
                toolStreamedNewline = text.endsWith('\n');
              }
            },
            onToolResult({ name, result, error, durationMs }) {
              if (!toolStreamedNewline) { process.stdout.write('\n'); toolStreamedNewline = true; }
              const dur = durationMs < 1000 ? `${durationMs}ms` : `${(durationMs / 1000).toFixed(1)}s`;
              if (error) console.log(red(`  ✗ ${name}: ${result.replace(/^ERROR:\s*/, '')} (${dur})`));
              else console.log(dim(`  ✓ ${name} selesai (${dur})`));
            },
          },
        });
      } catch (err) {
        if (showedThinking || streamed) process.stdout.write('\n');
        console.log(red(`error: ${err.message}`));
      }
    }
  } finally {
    session.close();
    rl.close();
  }
}
