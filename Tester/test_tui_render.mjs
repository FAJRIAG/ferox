/**
 * Smoke test TUI agentcli di pseudo-TTY.
 *
 * Kenapa perlu PTY: Ink mengaktifkan raw mode dan menolak render kalau stdin
 * bukan terminal. `script` (dipakai dari shell) memberi proses ini pty, jadi
 * kita bisa menguji jalur render + input + perintah lokal tanpa jaringan.
 *
 * Stub client:
 *   - pesan biasa        → balasan "echo: ..."
 *   - mengandung "use-skill" → tool_calls skill(long-jobs), membuktikan tool
 *     skill ter-render dan hasilnya masuk kembali ke percakapan
 *
 * Jalankan (dari Proyek/agentcli):
 *   { sleep 1; printf 'hello\r'; sleep 1; printf '/skills\r'; sleep 1;
 *     printf '/help\r'; sleep 1; printf '/model\r'; sleep 1; printf '/exit\r'; } \
 *     | script -q /dev/null node ../../Tester/test_tui_render.mjs
 */
import { App } from '../Proyek/agentcli/src/interfaces/tui/tui.mjs';

// Harness ini tinggal di Tester/, sedangkan react/ink terpasang di
// Proyek/agentcli/node_modules. Resolusi ESM mengikuti lokasi file, bukan cwd,
// jadi impor lewat path absolut relatif terhadap file ini.
const NM = new URL('../Proyek/agentcli/node_modules/', import.meta.url);
const React = (await import(new URL('react/index.js', NM).href)).default;
const { render } = await import(new URL('ink/build/index.js', NM).href);

const client = {
  baseURL: 'http://stub.local/v1',
  model: 'stub/tui-render',
  async chat(convo) {
    const last = convo.at(-1);
    if (last.role === 'tool') return { role: 'assistant', content: 'skill loaded (stub)' };
    if (String(last.content).includes('use-skill')) {
      return {
        role: 'assistant',
        content: '',
        tool_calls: [{
          id: 'call_1',
          type: 'function',
          function: { name: 'skill', arguments: '{"name":"long-jobs"}' },
        }],
      };
    }
    return { role: 'assistant', content: `echo: ${last.content}` };
  },
};

render(
  React.createElement(App, { client, cwd: process.cwd(), initialPrompt: '' }),
  { exitOnCtrlC: true },
);
