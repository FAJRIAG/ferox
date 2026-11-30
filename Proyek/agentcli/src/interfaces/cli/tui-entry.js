/**
 * Interface CLI — entrypoint khusus `agentcli-tui` (TTY → Ink TUI, non-TTY → fallback REPL).
 */
import React from 'react';
import { render } from 'ink';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { packageRoot } from '../../infrastructure/config/paths.js';
import { PROVIDERS } from '../../infrastructure/config/providers.js';
import { parseCliArgs } from './args.js';
import { createLLMClient } from './container.js';
import { App } from '../tui/tui.mjs';
import { runRepl } from '../repl/run-repl.js';

const opts = parseCliArgs();

if (opts.version) {
  const pkg = JSON.parse(readFileSync(path.join(packageRoot(import.meta.url), 'package.json'), 'utf8'));
  console.log(`agentcli-tui v${pkg.version}`);
  process.exit(0);
}

if (opts.help) {
  console.log(`usage: agentcli-tui [--provider p] [--model m] [-p "initial"] [--no-stream] [--resume [id]] [--sandbox]\nproviders: ${Object.keys(PROVIDERS).join(', ')}`);
  process.exit(0);
}

try {
  const client = createLLMClient(opts);
  const cwd = process.cwd();

  if (process.stdin.isTTY) {
    const { waitUntilExit } = render(
      React.createElement(App, {
        client,
        cwd,
        initialPrompt: opts.prompt,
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
  process.exit(1);
}
