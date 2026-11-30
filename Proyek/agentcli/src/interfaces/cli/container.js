/**
 * Composition Root — satu-satunya titik yang merakit adapter `infrastructure/`
 * ke kontrak port milik `application/` (Dependency Injection).
 */
import { AgentSession } from '../../application/agent-session.js';
import { createToolExecutor } from '../../application/tool-registry.js';
import { resolveProvider } from '../../infrastructure/config/providers.js';
import { LLMClient } from '../../infrastructure/llm/openai-client.js';
import { fileSessionRepository } from '../../infrastructure/persistence/file-session-repo.js';
import { CheckpointStore, formatUndoResult } from '../../infrastructure/persistence/file-checkpoint-repo.js';
import { discoverSkills, loadSkill } from '../../infrastructure/skills/file-skill-repo.js';
import { loadProjectContext } from '../../infrastructure/skills/project-context.js';
import {
  readFileTool,
  writeFileTool,
  editFileTool,
  listDirTool,
  globTool,
  grepTool,
} from '../../infrastructure/tools/fs-tools.js';
import { webFetch, webSearch } from '../../infrastructure/tools/web-client.js';
import { execDirectAsync, execSandboxedAsync, formatSandboxStatus } from '../../infrastructure/tools/os-sandbox.js';

/** Buat executor tool standar yang terhubung ke seluruh adapter infrastruktur. */
export function createDefaultToolExecutor() {
  return createToolExecutor({
    fs: {
      readFile: readFileTool,
      writeFile: writeFileTool,
      editFile: editFileTool,
      listDir: listDirTool,
      glob: globTool,
      grep: grepTool,
    },
    shell: {
      execDirect: execDirectAsync,
      execSandboxed: execSandboxedAsync,
    },
    skills: {
      discover: discoverSkills,
      load: loadSkill,
    },
    web: {
      fetch: webFetch,
      search: webSearch,
    },
  });
}

/** Singleton executor tool default untuk produksi & test integrasi. */
export const executeTool = createDefaultToolExecutor();

/** Paket port standar berbasis infrastruktur lokal (FS, HTTP, OS sandbox). */
export function createDefaultPorts() {
  return {
    sessions: fileSessionRepository,
    createCheckpoints: (sid) => new CheckpointStore(sid),
    skills: { discover: discoverSkills, load: loadSkill },
    loadProjectContext,
    executeTool,
    formatSandboxStatus,
    formatUndoResult,
  };
}

/** Rakit instance `AgentSession` dengan seluruh port standar. */
export function createAgentSession({ client, cwd, sandbox = false, mcp = null, ports = createDefaultPorts() }) {
  return new AgentSession({ client, cwd, sandbox, mcp, ports });
}

/** Rakit `LLMClient` dari opsi CLI hasil `parseCliArgs()`. */
export function createLLMClient(cliOpts) {
  const cfg = resolveProvider(cliOpts.providerName, {
    model: cliOpts.model,
    apiKey: cliOpts.apiKey,
    baseURL: cliOpts.baseURL,
  });
  return new LLMClient(cfg);
}
