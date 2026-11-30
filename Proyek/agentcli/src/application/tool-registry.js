/**
 * Application Service — skema definisi tool (TOOL_DEFS) dan factory dispatcher
 * `createToolExecutor(adapters)` berbasis Dependency Inversion.
 *
 * Tidak mengimpor modul `infrastructure/` secara langsung; seluruh adapter I/O
 * (fs, web, sandbox, skills) disuntikkan oleh Composition Root.
 */
import { isRiskyCommand } from '../domain/policy/security.js';

export const TOOL_DEFS = [
  {
    type: 'function',
    function: {
      name: 'read_file',
      description: 'Read a text file. Returns its full content.',
      parameters: {
        type: 'object',
        properties: { path: { type: 'string', description: 'Relative or absolute file path' } },
        required: ['path'],
      },
    },
  },
  {
    type: 'function',
    function: {
      name: 'write_file',
      description: 'Create or overwrite a text file with content.',
      parameters: {
        type: 'object',
        properties: {
          path: { type: 'string' },
          content: { type: 'string' },
        },
        required: ['path', 'content'],
      },
    },
  },
  {
    type: 'function',
    function: {
      name: 'list_dir',
      description: 'List files and folders in a directory.',
      parameters: {
        type: 'object',
        properties: { path: { type: 'string', description: 'Directory path, "." for cwd' } },
        required: ['path'],
      },
    },
  },
  {
    type: 'function',
    function: {
      name: 'run_bash',
      description:
        'Run a bash command and return stdout+stderr. Use for builds, tests, git, search. Dangerous commands may require user confirmation.',
      parameters: {
        type: 'object',
        properties: { command: { type: 'string' } },
        required: ['command'],
      },
    },
  },
  {
    type: 'function',
    function: {
      name: 'edit_file',
      description:
        'Replace an exact substring in a text file. old_string must match EXACTLY (including whitespace). If it occurs multiple times, either add surrounding context to make it unique or set replace_all=true.',
      parameters: {
        type: 'object',
        properties: {
          path: { type: 'string' },
          old_string: { type: 'string', description: 'Exact text to find' },
          new_string: { type: 'string', description: 'Replacement text' },
          replace_all: { type: 'boolean', description: 'Replace every occurrence (default false)' },
        },
        required: ['path', 'old_string', 'new_string'],
      },
    },
  },
  {
    type: 'function',
    function: {
      name: 'glob',
      description:
        'Find files by glob pattern (e.g. "src/**/*.js", "*.md"). Skips node_modules and .git. Returns matching paths, max 200.',
      parameters: {
        type: 'object',
        properties: {
          pattern: { type: 'string', description: 'Glob pattern, relative to path (default cwd)' },
          path: { type: 'string', description: 'Base directory, "." for cwd' },
        },
        required: ['pattern'],
      },
    },
  },
  {
    type: 'function',
    function: {
      name: 'grep',
      description:
        'Search file contents with a regular expression. Returns "path:line: text" matches, max 200. Use include to filter files by glob (e.g. "*.ts").',
      parameters: {
        type: 'object',
        properties: {
          pattern: { type: 'string', description: 'Regular expression (JavaScript syntax)' },
          path: { type: 'string', description: 'File or directory to search, "." for cwd' },
          include: { type: 'string', description: 'Glob filter for file names, e.g. "*.js"' },
        },
        required: ['pattern'],
      },
    },
  },
  {
    type: 'function',
    function: {
      name: 'skill',
      description:
        'Load the full instructions of a skill listed under "Available skills" in the system prompt. Call it once before starting work that matches a skill description.',
      parameters: {
        type: 'object',
        properties: {
          name: { type: 'string', description: 'Skill name exactly as listed in the system prompt' },
        },
        required: ['name'],
      },
    },
  },
  {
    type: 'function',
    function: {
      name: 'web_fetch',
      description:
        'Fetch a public HTTP/HTTPS URL and return readable text (HTML stripped) or raw JSON/text. Max 20,000 chars.',
      parameters: {
        type: 'object',
        properties: {
          url: { type: 'string', description: 'Public http:// or https:// URL' },
          max_chars: { type: 'integer', description: 'Optional max characters to return (default 20000)' },
        },
        required: ['url'],
      },
    },
  },
  {
    type: 'function',
    function: {
      name: 'web_search',
      description:
        'Search the web and return top results (title, URL, snippet). Use web_fetch afterward if you need the full content of a result.',
      parameters: {
        type: 'object',
        properties: {
          query: { type: 'string', description: 'Search query' },
          max_results: { type: 'integer', description: 'Number of results (default 5, max 20)' },
        },
        required: ['query'],
      },
    },
  },
];

/**
 * Buat fungsi `executeTool(name, args, ctx)` dengan adapter I/O yang disuntikkan.
 *
 * @param {object} adapters
 * @returns {(name: string, args: object, ctx: object) => Promise<string>}
 */
export function createToolExecutor(adapters) {
  return async function executeTool(name, args, {
    cwd,
    confirm,
    onBeforeWrite,
    onOutput,
    allowPrivateWeb = false,
    mcp = null,
    sandbox = false,
  }) {
    switch (name) {
      case 'read_file':
        return adapters.fs.readFile(args, { cwd });
      case 'write_file':
        return await adapters.fs.writeFile(args, { cwd, confirm, onBeforeWrite });
      case 'edit_file':
        return await adapters.fs.editFile(args, { cwd, confirm, onBeforeWrite });
      case 'list_dir':
        return adapters.fs.listDir(args, { cwd });
      case 'glob':
        return adapters.fs.glob(args, { cwd });
      case 'grep':
        return adapters.fs.grep(args, { cwd });
      case 'run_bash': {
        if (typeof args.command !== 'string' || !args.command.trim()) {
          return 'ERROR: command must be a non-empty string';
        }
        if (isRiskyCommand(args.command) && !(await confirm(`Run risky command?\n  $ ${args.command}`))) {
          return 'CANCELLED by user';
        }
        return sandbox
          ? await adapters.shell.execSandboxed(args.command, { cwd, timeout: 60_000, maxBuffer: 1024 * 1024, onOutput })
          : await adapters.shell.execDirect(args.command, { cwd, timeout: 60_000, maxBuffer: 1024 * 1024, onOutput });
      }
      case 'skill': {
        const body = adapters.skills.load(cwd, args.name);
        if (body === null) {
          const names = adapters.skills.discover(cwd).map((s) => s.name);
          return names.length
            ? `ERROR: unknown skill "${args.name}". Available: ${names.join(', ')}`
            : 'ERROR: no skills found. Create skills/<name>/SKILL.md or ~/.config/agentcli/skills/<name>/SKILL.md.';
        }
        return body.trim() || `(skill "${args.name}" is empty)`;
      }
      case 'web_fetch':
        return await adapters.web.fetch(args.url, {
          maxChars: args.max_chars ?? 20_000,
          allowPrivate: allowPrivateWeb,
        });
      case 'web_search':
        return await adapters.web.search(args.query, {
          maxResults: args.max_results ?? 5,
          allowPrivate: allowPrivateWeb,
        });
      default:
        if (mcp?.isMcpTool(name)) {
          return await mcp.callTool(name, args);
        }
        return `unknown tool: ${name}`;
    }
  };
}
