/**
 * Interface CLI — entrypoint utama `agentcli` (routing headless / TUI / REPL).
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { packageRoot } from '../../infrastructure/config/paths.js';
import { PROVIDERS } from '../../infrastructure/config/providers.js';
import { parseCliArgs } from './args.js';
import { createLLMClient } from './container.js';
import { runHeadless } from '../headless/run-headless.js';
import { runRepl } from '../repl/run-repl.js';

const opts = parseCliArgs();

if (opts.version) {
  const pkg = JSON.parse(readFileSync(path.join(packageRoot(import.meta.url), 'package.json'), 'utf8'));
  console.log(`agentcli v${pkg.version}`);
  process.exit(0);
}

if (opts.help) {
  console.log([
    'usage: agentcli [options]',
    '',
    'options:',
    '  --provider <name>   provider preset (default: fajriag / $AGENT_PROVIDER)',
    '  --model <id>        override model ID',
    '  --api-key <key>     API key eksplisit',
    '  --base-url <url>    override endpoint OpenAI-compatible',
    '  -p, --prompt <txt>  mode headless sekali jalan',
    '  -y, --yes           izinkan aksi berisiko di mode headless',
    '  --repl              paksa mode REPL teks murni',
    '  --no-stream         matikan streaming SSE',
    '  -r, --resume [ref]  lanjutkan sesi terakhir (atau nomor/ID sesi)',
    '  --sandbox           aktifkan sandbox OS untuk run_bash',
    '  -v, --version       tampilkan versi',
    '  -h, --help          tampilkan bantuan ini',
    '',
    `providers: ${Object.keys(PROVIDERS).join(', ')}`,
  ].join('\n'));
  process.exit(0);
}

try {
  const client = createLLMClient(opts);
  const cwd = process.cwd();

  if (opts.prompt !== undefined) {
    await runHeadless(client, cwd, opts.prompt, {
      yes: opts.yes,
      noStream: opts.noStream,
      sandbox: opts.sandbox,
    });
  } else if (process.stdin.isTTY && !opts.forceRepl) {
    const [{ default: React }, { render }, { App }] = await Promise.all([
      import('react'),
      import('ink'),
      import('../tui/tui.mjs'),
    ]);
    const { waitUntilExit } = render(
      React.createElement(App, {
        client,
        cwd,
        stream: !opts.noStream,
        resume: opts.resume,
        sandbox: opts.sandbox,
      }),
      { exitOnCtrlC: false },
    );
    await waitUntilExit();
    process.exit(0);
  } else {
    await runRepl(client, cwd, {
      noStream: opts.noStream,
      resume: opts.resume,
      sandbox: opts.sandbox,
    });
  }
} catch (err) {
  console.error(`\x1b[31m${err.message}\x1b[0m`);
  console.error(`providers: ${Object.keys(PROVIDERS).join(', ')}`);
  console.error('usage: agentcli [--provider p] [--model m] [-p "prompt" | TUI/REPL] [--yes] [--no-stream] [--repl] [--resume [id]] [--sandbox]');
  process.exit(1);
}
