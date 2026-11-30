/**
 * Interface TUI — komponen presentasional Ink (tanpa logika bisnis / domain).
 */
import React from 'react';
import { Box, Text, useInput } from 'ink';
import Spinner from 'ink-spinner';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { packageRoot } from '../../infrastructure/config/paths.js';
import { summarizeToolArgs } from '../../domain/conversation/message.js';

export function formatDuration(ms) {
  if (ms == null || ms < 0) return '';
  if (ms < 1000) return `${Math.round(ms)}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

const VERSION = (() => {
  try {
    return JSON.parse(readFileSync(path.join(packageRoot(import.meta.url), 'package.json'), 'utf8')).version;
  } catch {
    return 'dev';
  }
})();

export const shortModel = (m) => String(m ?? '').split('/').pop();

function providerHost(url) {
  try { return new URL(url).host; } catch { return url; }
}

/** Logo blok berwarna + identitas agent (gaya Antigravity/Gemini CLI). */
export function Header({ client, cwd }) {
  return (
    <Box marginBottom={1}>
      <Box flexDirection="column">
        <Text color="#61afef">  ██████  </Text>
        <Text color="#c678dd"> ██    ██ </Text>
        <Text color="#98c379"> ████████ </Text>
        <Text color="#e5c07b"> ██    ██ </Text>
        <Text color="#56b6c2"> ██    ██ </Text>
      </Box>
      <Box flexDirection="column" marginLeft={2}>
        <Text bold color="white">agentcli <Text dimColor>v{VERSION}</Text></Text>
        <Text dimColor>{providerHost(client.baseURL)} · {shortModel(client.model)}</Text>
        <Text dimColor>{cwd}</Text>
      </Box>
    </Box>
  );
}

/** Notice box: border kiri kuning, esc untuk tutup. */
export function Notice() {
  return (
    <Box borderStyle="single" borderTop={false} borderBottom={false} borderRight={false}
         borderColor="yellow" paddingLeft={1} flexDirection="column" marginBottom={1}>
      <Text bold>Tips</Text>
      <Text dimColor>/help bantuan · /model ganti model · /resume sesi · /clear reset · /quit keluar</Text>
      <Text dimColor>esc to dismiss</Text>
    </Box>
  );
}

/** Dialog konfirmasi y/n (mode confirm) — dirender di atas baris input. */
export function ConfirmDialog({ question }) {
  return (
    <Box borderStyle="round" borderColor="yellow" paddingX={1} flexDirection="column" marginBottom={1}>
      <Text>{question}</Text>
      <Text color="yellow">y = lanjutkan · n / esc = batalkan</Text>
    </Box>
  );
}

/** Picker interaktif `/model`: navigasi ↑/↓, filter live, enter pilih, esc batal. */
export function ModelPicker({ picker, activeModel }) {
  const MAX_VISIBLE = 10;
  const filtered = picker.filter
    ? picker.models.filter((m) => m.toLowerCase().includes(picker.filter.toLowerCase()))
    : picker.models;
  const idx = Math.min(picker.index, Math.max(0, filtered.length - 1));
  const start = Math.max(0, Math.min(idx - Math.floor(MAX_VISIBLE / 2), filtered.length - MAX_VISIBLE));
  const visible = filtered.slice(start, start + MAX_VISIBLE);

  return (
    <Box borderStyle="round" borderColor="cyan" paddingX={1} flexDirection="column" marginBottom={1}>
      <Text bold color="cyan">Pilih model <Text dimColor>(aktif: {shortModel(activeModel)})</Text></Text>
      <Text dimColor>filter: {picker.filter || '(ketik untuk menyaring atau nomor)'}</Text>
      {visible.length ? visible.map((m, i) => {
        const realIdx = start + i;
        const selected = realIdx === idx;
        return (
          <Text key={m} color={selected ? 'cyan' : undefined} bold={selected}>
            {selected ? '▸ ' : '  '}{String(realIdx + 1).padStart(2)}. {m}{m === activeModel ? ' *' : ''}
          </Text>
        );
      }) : (
        <Text dimColor>  (tidak ada yang cocok — enter pakai "{picker.filter}" sebagai ID literal)</Text>
      )}
      <Text dimColor>↑/↓ geser · enter pilih · esc batal ({filtered.length} model)</Text>
    </Box>
  );
}

export function UserBlock({ text }) {
  return (
    <Box flexDirection="column" marginBottom={1}>
      <Box borderStyle="round" borderColor="cyan" paddingX={1}>
        <Text color="cyan">&gt; {text}</Text>
      </Box>
    </Box>
  );
}

export function AssistantBlock({ text }) {
  if (!text) return null;
  return (
    <Box flexDirection="column" marginBottom={1}>
      <Box borderStyle="round" borderColor="green" paddingX={1}>
        <Text>{text}</Text>
      </Box>
    </Box>
  );
}

export function StreamingBlock({ text }) {
  return (
    <Box flexDirection="column" marginBottom={1}>
      <Box borderStyle="round" borderColor="green" paddingX={1}>
        <Text>{text}<Text color="cyan">▋</Text></Text>
      </Box>
    </Box>
  );
}

/**
 * Panel aktivitas live: menampilkan spinner + fase aktif + nomor ronde + waktu berjalan,
 * ditambah pratinjau live reasoning model dan output live tool (mis. stdout `run_bash`).
 */
export function ActivityPanel({ activity, elapsedMs }) {
  const phase = activity?.phase || 'Memproses…';
  const roundLabel = activity?.round ? ` · ronde ${activity.round}/${activity.maxRounds}` : '';
  const timeLabel = elapsedMs > 0 ? ` · ${formatDuration(elapsedMs)}` : '';
  const reasoningLines = activity?.reasoning
    ? String(activity.reasoning).trim().split('\n').slice(-6).join('\n')
    : '';
  const outputLines = activity?.toolOutput
    ? String(activity.toolOutput).trimEnd().split('\n').slice(-8).join('\n')
    : '';

  return (
    <Box flexDirection="column" marginBottom={1}>
      <Box>
        <Text color="cyan"><Spinner type="dots" /> </Text>
        <Text bold color="cyan">{phase}</Text>
        <Text dimColor>{roundLabel}{timeLabel}</Text>
      </Box>
      {reasoningLines ? (
        <Box borderStyle="single" borderTop={false} borderBottom={false} borderRight={false}
             borderColor="gray" paddingLeft={1} marginTop={0} flexDirection="column">
          <Text dimColor italic>💭 {reasoningLines}▋</Text>
        </Box>
      ) : null}
      {outputLines ? (
        <Box borderStyle="round" borderColor="gray" paddingX={1} marginLeft={2} flexDirection="column">
          <Text dimColor>{outputLines}<Text color="yellow">▋</Text></Text>
        </Box>
      ) : null}
    </Box>
  );
}

export function ToolBlock({ name, args, result, error, durationMs }) {
  const summary = summarizeToolArgs(name, args);
  const label = error ? `✗ ${name}` : `⚙ ${name}`;
  const color = error ? 'red' : 'yellow';
  const dur = durationMs != null ? ` (${formatDuration(durationMs)})` : '';
  return (
    <Box flexDirection="column" marginBottom={1} paddingLeft={2}>
      <Text color={color}>{label} <Text dimColor>{summary}{dur}</Text></Text>
      {result != null && (
        <Box borderStyle="round" borderColor="gray" paddingX={1}>
          <Text dimColor>{String(result).split('\n').slice(0, 8).join('\n')}</Text>
        </Box>
      )}
    </Box>
  );
}

/** Input satu baris berbasis `useInput` (menangani chunk paste/PTY `teks\r` & Ctrl+U). */
export function TextInput({ value, onChange, onSubmit, onCycleMode, disabled }) {
  useInput((data, key) => {
    if (key.ctrl && data === 'u') { onChange(''); return; }
    if (key.ctrl || key.meta) return; // Ctrl+C / Ctrl+D ditangani handler global App; cegah huruf nyasar masuk input
    if (key.tab) { onCycleMode(); return; }
    if (key.return) { onSubmit(value); return; }
    if (key.backspace || key.delete) { onChange(value.slice(0, -1)); return; }
    if (key.upArrow || key.downArrow || key.pageUp || key.pageDown || key.escape) return;
    if (!data) return;
    const nl = data.search(/[\r\n]/);
    if (nl !== -1) {
      const head = value + data.slice(0, nl);
      onChange(head);
      onSubmit(head);
      return;
    }
    onChange(value + data);
  }, { isActive: !disabled });
  return null;
}
