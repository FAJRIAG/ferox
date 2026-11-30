/**
 * Interface Headless — delivery adapter sekali jalan (`agentcli -p "..."`).
 *
 * Jawaban final ditulis ke stdout, log eksekusi tool ke stderr (aman untuk pipe).
 */
import { runTurn } from '../../application/run-turn.js';
import { McpManager } from '../../infrastructure/mcp/stdio-mcp-manager.js';
import { createAgentSession } from '../cli/container.js';

const dim = (s) => `\x1b[2m${s}\x1b[0m`;
const yellow = (s) => `\x1b[33m${s}\x1b[0m`;
const red = (s) => `\x1b[31m${s}\x1b[0m`;

export async function runHeadless(client, cwd, prompt, { yes = false, noStream = false, sandbox = false } = {}) {
  const mcp = await McpManager.create(cwd);
  const session = createAgentSession({ client, cwd, sandbox, mcp });
  session.checkpoints = null; // mode sekali jalan tidak menyimpan checkpoint

  const confirm = (q) => {
    if (!yes) {
      console.error(yellow(`SKIPPED (needs --yes): ${q.replace(/\n/g, ' ')}`));
      return Promise.resolve(false);
    }
    return Promise.resolve(true);
  };

  try {
    let streamed = false;
    await runTurn(session, prompt, {
      confirm,
      stream: !noStream,
      autoSave: false,
      observer: {
        onRoundStart({ round, maxRounds }) {
          console.error(dim(`  … ronde ${round}/${maxRounds}`));
        },
        onDelta(t) {
          streamed = true;
          process.stdout.write(t);
        },
        onAssistantMessage(msg) {
          if (streamed) {
            process.stdout.write('\n');
            streamed = false;
          } else if (msg.content && !msg.tool_calls?.length) {
            console.log(msg.content);
          }
        },
        onToolStart({ name, summary }) {
          console.error(dim(`  ⚙ ${name} ${summary}`));
        },
        onToolResult({ name, error, durationMs }) {
          const dur = durationMs < 1000 ? `${durationMs}ms` : `${(durationMs / 1000).toFixed(1)}s`;
          if (error) console.error(red(`  ✗ ${name} (${dur})`));
          else console.error(dim(`  ✓ ${name} (${dur})`));
        },
        onMaxRounds(max) {
          console.error(red(`stopped after ${max} tool rounds`));
        },
      },
    });
  } finally {
    session.close();
  }
}
