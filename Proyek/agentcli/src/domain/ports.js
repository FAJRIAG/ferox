/**
 * Kontrak Port (Dependency Inversion) untuk arsitektur DDD agentcli.
 *
 * Lapisan `domain` dan `application` hanya bergantung pada bentuk kontrak ini,
 * bukan pada detail implementasi I/O di `infrastructure` atau UI di `interfaces`.
 *
 * @typedef {object} UsageRecord
 * @property {number} promptTokens
 * @property {number} completionTokens
 * @property {number} totalTokens
 * @property {boolean} estimated
 *
 * @typedef {object} LLMPort
 * @property {string} baseURL
 * @property {string} model
 * @property {(messages: Array<object>, tools?: Array<object>, opts?: {onDelta?: (t: string) => void, onUsage?: (u: UsageRecord) => void}) => Promise<object>} chat
 * @property {() => Record<string, string>} [headers]
 *
 * @typedef {object} SessionRepositoryPort
 * @property {(session: {id: string, cwd: string, model: string, messages: Array<object>}) => string} save
 * @property {(opts?: {cwd?: string, limit?: number}) => Array<object>} list
 * @property {(ref: string|number) => object|null} load
 *
 * @typedef {object} CheckpointStorePort
 * @property {(sessionId: string) => void} reset
 * @property {(label: string, convoLength: number) => void} beginTurn
 * @property {(absPath: string) => void} captureFile
 * @property {() => object|null} commitTurn
 * @property {() => Array<object>} list
 * @property {(ref?: string|number|null, messages?: Array<object>|null) => object} undo
 * @property {(cwd: string) => string} formatList
 *
 * @typedef {object} McpGatewayPort
 * @property {() => Promise<void>} reload
 * @property {() => Array<object>} toolDefs
 * @property {(name: string) => boolean} isMcpTool
 * @property {(name: string, args: object) => Promise<string>} callTool
 * @property {() => string} formatStatus
 * @property {() => void} closeAll
 *
 * @typedef {object} TurnObserver
 * @property {(delta: string) => void} [onDelta]
 * @property {(usage: UsageRecord) => void} [onUsage]
 * @property {(msg: object, streamedText: string) => void} [onAssistantMessage]
 * @property {(info: {name: string, args: object, summary: string}) => void} [onToolStart]
 * @property {(info: {name: string, args: object, summary: string, result: string, error: boolean}) => void} [onToolResult]
 */

export {};
