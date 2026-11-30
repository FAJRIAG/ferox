/**
 * Interface CLI — parser argumen baris perintah tunggal untuk `agentcli` dan `agentcli-tui`.
 */

/**
 * Parse argv (tanpa node & script path) menjadi objek opsi CLI terstruktur.
 *
 * @param {string[]} [argv=process.argv.slice(2)]
 * @param {NodeJS.ProcessEnv} [env=process.env]
 */
export function parseCliArgs(argv = process.argv.slice(2), env = process.env) {
  const flag = (name) => {
    for (const pre of ['--', '-']) {
      const key = pre + name;
      for (let i = 0; i < argv.length; i++) {
        if (argv[i] === key) {
          const next = argv[i + 1];
          if (next === undefined) return undefined;
          // Khusus prompt (-p/--prompt) boleh dimulai dengan '-'; flag lain tidak boleh menelan flag berikutnya.
          if (name !== 'p' && name !== 'prompt' && next.startsWith('-')) return undefined;
          return next;
        }
        if (argv[i].startsWith(key + '=')) {
          return argv[i].slice(key.length + 1);
        }
      }
    }
    return undefined;
  };

  const optionalFlag = (name) => {
    for (const pre of ['--', '-']) {
      const key = pre + name;
      for (let i = 0; i < argv.length; i++) {
        if (argv[i] === key) {
          const next = argv[i + 1];
          return next && !next.startsWith('-') ? next : true;
        }
        if (argv[i].startsWith(key + '=')) {
          const val = argv[i].slice(key.length + 1);
          return val || true;
        }
      }
    }
    return null;
  };

  return {
    help: argv.includes('--help') || argv.includes('-h'),
    version: argv.includes('--version') || argv.includes('-v'),
    providerName: flag('provider') ?? env.AGENT_PROVIDER ?? 'fajriag',
    model: flag('model'),
    apiKey: flag('api-key'),
    baseURL: flag('base-url'),
    prompt: flag('p') ?? flag('prompt'),
    yes: argv.includes('--yes') || argv.includes('-y'),
    noStream: argv.includes('--no-stream'),
    forceRepl: argv.includes('--repl'),
    resume: optionalFlag('resume') ?? optionalFlag('r'),
    sandbox: argv.includes('--sandbox') || env.AGENTCLI_SANDBOX === '1',
  };
}
