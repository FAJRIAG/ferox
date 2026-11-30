/**
 * Interface TUI — controller Ink tipis.
 *
 * ⚠ Setelah mengubah file di `interfaces/tui/`, jalankan `npm run build`
 * untuk men-generate ulang `src/interfaces/tui/tui.mjs`.
 *
 * Seluruh logika sesi, agent loop, dan slash command didelegasikan ke lapisan
 * `application/` (`AgentSession`, `runTurn`, `dispatchSlashCommand`).
 */
import React, { useState, useCallback, useRef, useEffect } from 'react';
import { Box, Text, Static, useInput, useApp } from 'ink';
import { messagesToBlocks } from '../../domain/conversation/message.js';
import { runTurn } from '../../application/run-turn.js';
import { dispatchSlashCommand } from '../../application/slash-commands.js';
import { fetchModels, switchModel } from '../../infrastructure/llm/openai-client.js';
import { McpManager } from '../../infrastructure/mcp/stdio-mcp-manager.js';
import { createAgentSession } from '../cli/container.js';
import {
  Header,
  Notice,
  ConfirmDialog,
  ModelPicker,
  UserBlock,
  AssistantBlock,
  StreamingBlock,
  ActivityPanel,
  ToolBlock,
  TextInput,
  shortModel,
} from './components.jsx';

export function App({ client, cwd, initialPrompt, stream = true, resume = null, sandbox: initialSandbox = false }) {
  // Inisialisasi AgentSession sekali pada render pertama (termasuk --resume).
  const initRef = useRef(null);
  if (!initRef.current) {
    const session = createAgentSession({ client, cwd, sandbox: initialSandbox });
    let blocks = [];
    if (resume) {
      const res = session.resume(resume);
      blocks = res.ok
        ? [...messagesToBlocks(session.messages), { kind: 'assistant', text: `sesi dimuat: ${res.id} (${res.turns} turn)` }]
        : [{ kind: 'assistant', text: `${res.reason} — mulai sesi baru` }];
    }
    initRef.current = { session, blocks };
  }

  const sessionRef = useRef(initRef.current.session);
  const mcpReadyRef = useRef(null);
  const { exit: inkExit } = useApp();

  const [messages, setMessages] = useState(initRef.current.blocks);
  const [staticEpoch, setStaticEpoch] = useState(0);
  const [busy, setBusy] = useState(false);
  const [input, setInput] = useState(initialPrompt ?? '');
  const [mode, setMode] = useState('auto');
  const [sandbox, setSandbox] = useState(Boolean(initialSandbox));
  const [pending, setPending] = useState(null);
  const [modelPicker, setModelPicker] = useState(null);
  const [modelName, setModelName] = useState(client.model);
  const [usageTick, setUsageTick] = useState(0);
  const [notice, setNotice] = useState(true);
  const [live, setLive] = useState('');
  const [activity, setActivity] = useState(null);
  const [elapsedMs, setElapsedMs] = useState(0);

  const liveRef = useRef('');
  const activityRef = useRef({ phase: '', round: 0, maxRounds: 0, reasoning: '', toolOutput: '' });
  const liveTimerRef = useRef(null);
  const busyStartRef = useRef(0);
  const busyRef = useRef(false);
  const modeRef = useRef('auto');

  useEffect(() => {
    const mgr = new McpManager(cwd);
    sessionRef.current.mcp = mgr;
    mcpReadyRef.current = mgr.reload().catch(() => {});
    return () => {
      clearTimeout(liveTimerRef.current);
      mgr.closeAll();
    };
  }, [cwd]);

  // Timer waktu berjalan selama agent sedang bekerja supaya terlihat hidup dan tidak menggantung.
  useEffect(() => {
    if (!busy) {
      setElapsedMs(0);
      return;
    }
    busyStartRef.current = Date.now();
    const id = setInterval(() => setElapsedMs(Date.now() - busyStartRef.current), 200);
    return () => clearInterval(id);
  }, [busy]);

  const scheduleLive = useCallback(() => {
    if (liveTimerRef.current) return;
    liveTimerRef.current = setTimeout(() => {
      liveTimerRef.current = null;
      setLive(liveRef.current);
      setActivity({ ...activityRef.current });
    }, 60);
  }, []);

  const flushActivity = useCallback((patch) => {
    Object.assign(activityRef.current, patch);
    setActivity({ ...activityRef.current });
  }, []);

  const resetLive = useCallback(() => {
    liveRef.current = '';
    activityRef.current.reasoning = '';
    activityRef.current.toolOutput = '';
    if (liveTimerRef.current) {
      clearTimeout(liveTimerRef.current);
      liveTimerRef.current = null;
    }
    setLive('');
    setActivity({ ...activityRef.current });
  }, []);

  const cycleMode = useCallback(() => {
    setMode((m) => {
      const next = m === 'auto' ? 'confirm' : 'auto';
      modeRef.current = next;
      return next;
    });
  }, []);

  const push = useCallback((block) => setMessages((m) => [...m, block]), []);

  const exitApp = useCallback(() => {
    clearTimeout(liveTimerRef.current);
    sessionRef.current.close();
    inkExit();
  }, [inkExit]);

  const submit = useCallback(async (override) => {
    const text = String(override ?? input).trim();
    if (!text) return;
    // `/quit`, `/exit`, `/q` selalu bekerja seketika bahkan saat agent sedang sibuk.
    if (text === '/exit' || text === '/quit' || text === '/q') {
      exitApp();
      return;
    }
    if (busyRef.current) return;

    const session = sessionRef.current;

    // Jalur slash command tunggal (shared dengan REPL via application/slash-commands.js).
    if (text.startsWith('/')) {
      setInput('');
      setBusy(true); busyRef.current = true;
      flushActivity({ phase: `Menjalankan ${text.split(' ')[0]}…`, round: 0, maxRounds: 0, reasoning: '', toolOutput: '' });
      try {
        const cmd = await dispatchSlashCommand(session, text, {
          surface: 'tui',
          ensureMcpReady: () => mcpReadyRef.current,
          onUsage: () => setUsageTick((t) => t + 1),
        });
        if (cmd.handled) {
          if (cmd.action === 'exit') { exitApp(); return; }
          if (cmd.action === 'model') {
            let models = [];
            let fetchErr = null;
            try { models = await fetchModels(client, cmd.arg || undefined); } catch (err) { fetchErr = err; }
            if (cmd.arg && (models.includes(cmd.arg) || !models.length)) {
              switchModel(client, cmd.arg);
              setModelName(cmd.arg);
              push({ kind: 'assistant', text: `model diganti → ${cmd.arg}` });
            } else if (fetchErr) {
              push({ kind: 'assistant', text: `${fetchErr.message}\nmodel aktif: ${client.model}\nketik manual: /model <model-id>` });
            } else if (!models.length) {
              push({ kind: 'assistant', text: 'tidak ada model yang cocok' });
            } else {
              setModelPicker({ models, filter: '', index: 0 });
            }
            return;
          }
          if (cmd.action === 'sandbox-changed') {
            setSandbox(session.sandbox);
            push({ kind: 'assistant', text: cmd.output });
            return;
          }
          if (cmd.action === 'cleared') {
            setMessages([]);
            setStaticEpoch((e) => e + 1);
            setUsageTick((t) => t + 1);
            return;
          }
          if (cmd.action === 'history-replaced') {
            setMessages([
              ...messagesToBlocks(session.messages),
              { kind: 'assistant', text: cmd.output },
            ]);
            setStaticEpoch((e) => e + 1);
            setUsageTick((t) => t + 1);
            return;
          }
          if (cmd.output) push({ kind: 'assistant', text: cmd.output });
          return;
        }
      } finally {
        setActivity(null);
        setBusy(false); busyRef.current = false;
      }
    }

    setInput('');
    setBusy(true); busyRef.current = true;
    flushActivity({ phase: 'Menyiapkan konteks…', round: 1, maxRounds: 25, reasoning: '', toolOutput: '' });
    push({ kind: 'user', text });

    const confirm = (q) => {
      if (modeRef.current === 'auto') {
        push({ kind: 'tool', name: 'confirm', args: { command: q }, result: 'AUTO-APPROVED (auto mode)' });
        return Promise.resolve(true);
      }
      return new Promise((resolve) => setPending({ question: q, resolve }));
    };

    try {
      await mcpReadyRef.current;
      await runTurn(session, text, {
        confirm,
        stream,
        observer: {
          onRoundStart({ round, maxRounds }) {
            liveRef.current = '';
            flushActivity({ phase: 'Menghubungi model…', round, maxRounds, reasoning: '', toolOutput: '' });
          },
          onReasoningDelta(chunk) {
            activityRef.current.phase = 'Model berpikir…';
            activityRef.current.reasoning = (activityRef.current.reasoning + chunk).slice(-4000);
            scheduleLive();
          },
          onToolCallDelta({ name, argBytes }) {
            activityRef.current.phase = `Menyiapkan tool: ${name}${argBytes ? ` (${argBytes} B)` : ''}…`;
            scheduleLive();
          },
          onDelta(chunk) {
            activityRef.current.phase = 'Menulis jawaban…';
            activityRef.current.reasoning = '';
            liveRef.current += chunk;
            scheduleLive();
          },
          onUsage() {
            setUsageTick((t) => t + 1);
          },
          onAssistantMessage(msg, streamedText) {
            resetLive();
            if (msg.content) push({ kind: 'assistant', text: msg.content });
            else if (streamedText) push({ kind: 'assistant', text: streamedText });
          },
          onToolStart({ name, summary, round }) {
            const clipped = summary ? ` ${String(summary).slice(0, 60)}` : '';
            flushActivity({ phase: `Menjalankan ⚙ ${name}${clipped}`, round, toolOutput: '', reasoning: '' });
          },
          onToolOutput({ chunk }) {
            activityRef.current.toolOutput = (activityRef.current.toolOutput + chunk).slice(-4000);
            scheduleLive();
          },
          onToolResult({ name, args, result, error, durationMs }) {
            flushActivity({ toolOutput: '' });
            push({ kind: 'tool', name, args, result, error, durationMs });
          },
        },
      });
    } catch (err) {
      resetLive();
      push({ kind: 'assistant', text: `error: ${err.message}` });
    } finally {
      setActivity(null);
      setBusy(false); busyRef.current = false;
    }
  }, [input, client, push, stream, scheduleLive, flushActivity, resetLive, exitApp]);

  // Handler global keluar: Ctrl+C kapan saja, Ctrl+D saat input kosong (aktif bahkan saat dialog/busy).
  useInput((chars, key) => {
    if (key.ctrl && (chars === 'c' || (chars === 'd' && !input))) {
      exitApp();
    }
  });

  // Handler global: konfirmasi y/n.
  useInput((chars, key) => {
    if (!pending) return;
    if (/^y$/i.test(chars) || key.return) { pending.resolve(true); setPending(null); }
    else if (/^n$/i.test(chars) || key.escape) { pending.resolve(false); setPending(null); }
  }, { isActive: !!pending });

  // Handler global: picker `/model`.
  useInput((chars, key) => {
    if (!modelPicker) return;
    const filtered = modelPicker.filter
      ? modelPicker.models.filter((m) => m.toLowerCase().includes(modelPicker.filter.toLowerCase()))
      : modelPicker.models;
    const idx = Math.min(modelPicker.index, Math.max(0, filtered.length - 1));

    const commitPick = (rawFilter) => {
      const f = rawFilter.trim();
      const list = f
        ? modelPicker.models.filter((m) => m.toLowerCase().includes(f.toLowerCase()))
        : modelPicker.models;
      let chosen = list[Math.min(modelPicker.index, Math.max(0, list.length - 1))];
      if (!chosen && f) {
        const byNum = Number.parseInt(f, 10);
        chosen = Number.isInteger(byNum) && String(byNum) === f && byNum >= 1 && byNum <= modelPicker.models.length
          ? modelPicker.models[byNum - 1]
          : f;
      }
      setModelPicker(null);
      if (chosen) {
        switchModel(client, chosen);
        setModelName(chosen);
        push({ kind: 'assistant', text: `model diganti → ${chosen}` });
      }
    };

    if (key.escape) { setModelPicker(null); push({ kind: 'assistant', text: 'pemilihan model dibatalkan' }); return; }
    if (key.upArrow) { setModelPicker((p) => ({ ...p, index: Math.max(0, idx - 1) })); return; }
    if (key.downArrow) { setModelPicker((p) => ({ ...p, index: Math.min(Math.max(0, filtered.length - 1), idx + 1) })); return; }
    if (key.return) { commitPick(modelPicker.filter); return; }
    if (key.backspace || key.delete) { setModelPicker((p) => ({ ...p, filter: p.filter.slice(0, -1), index: 0 })); return; }
    if (key.ctrl || key.meta || !chars) return;
    const nl = chars.search(/[\r\n]/);
    if (nl !== -1) { commitPick(modelPicker.filter + chars.slice(0, nl)); return; }
    setModelPicker((p) => ({ ...p, filter: p.filter + chars, index: 0 }));
  }, { isActive: !!modelPicker && !pending });

  useInput((chars, key) => {
    if (key.escape) setNotice(false);
  }, { isActive: notice && !pending && !modelPicker });

  return (
    <Box flexDirection="column" height="100%">
      <Static key={staticEpoch} items={[{ kind: 'header' }, ...messages]}>
        {(m, i) => m.kind === 'header'
          ? <Header key={i} client={client} cwd={cwd} />
          : m.kind === 'user'
          ? <UserBlock key={i} text={m.text} />
          : m.kind === 'assistant'
          ? <AssistantBlock key={i} text={m.text} />
          : <ToolBlock key={i} {...m} />}
      </Static>

      <Box flexDirection="column">
        {notice && <Notice />}
        {busy && live ? <StreamingBlock text={live} /> : null}
        {busy && <ActivityPanel activity={activity} elapsedMs={elapsedMs} />}
        {pending && <ConfirmDialog question={pending.question} />}
        {modelPicker && <ModelPicker picker={modelPicker} activeModel={modelName} />}

        <Box marginTop={1} flexDirection="column">
          <Text dimColor>
            {mode === 'auto'
              ? 'auto mode: edits & safe commands auto-approved (shift+tab to cycle)'
              : 'confirm mode: ask before edits & risky commands (shift+tab to cycle)'}
          </Text>
          <Box borderStyle="round" borderColor={busy ? 'gray' : 'cyan'} paddingX={1}>
            <Text color="cyan">&gt; </Text>
            {input ? <Text>{input}</Text> : <Text dimColor>{pending || modelPicker ? 'pilih di dialog atas…' : 'Type a message…'}</Text>}
            <Text inverse> </Text>
            <TextInput
              value={input}
              onChange={setInput}
              onSubmit={submit}
              onCycleMode={cycleMode}
              onExit={exitApp}
              disabled={!!pending || !!modelPicker}
            />
          </Box>
          <Box justifyContent="space-between">
            <Text dimColor>? /help · /quit atau Ctrl+C keluar</Text>
            <Text dimColor>
              <Text color={mode === 'auto' ? 'green' : 'yellow'}>{mode}</Text>
              {sandbox ? <Text color="cyan">{' · sandbox'}</Text> : null}
              {' · '}{shortModel(modelName)}{' · '}{sessionRef.current.usage.formatFooter(sessionRef.current.messages)}
              {usageTick < 0 ? '' : ''}
            </Text>
          </Box>
        </Box>
      </Box>
    </Box>
  );
}
