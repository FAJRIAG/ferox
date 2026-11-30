/**
 * Lapisan tool: mendefinisikan tool yang tersedia untuk agent (skema
 * function-calling OpenAI), dan menyediakan pintu eksekusi dari
 * "nama tool + parameter" ke "efek samping nyata".
 *
 * Batasan desain:
 *   - Semua path file di-resolve relatif terhadap cwd sebelum dipakai,
 *     mencegah model merangkai path relatif menjadi lokasi yang tidak diinginkan
 *   - Semua hasil tool berupa string — content pada message tool di LLM API
 *     hanya menerima teks
 *   - Tool tidak boleh process.exit / throw sampai lapisan atas: error
 *     dikembalikan sebagai string ke model, biarkan dia bisa mengoreksi diri
 */
import { execSync } from 'node:child_process';
// Semua tool di lapisan ini sinkron (executeTool mengembalikan string, bukan Promise),
// jadi pakai varian *Sync — jangan campur dengan node:fs/promises.
import { readFileSync, writeFileSync, statSync, readdirSync } from 'node:fs';
import path from 'node:path';
// Skill dimuat on-demand: system prompt hanya memuat katalog (nama + deskripsi),
// isi penuh baru masuk konteks lewat tool `skill` — pola Agent Skills pi/free-pi-cli.
import { discoverSkills, loadSkill } from './skills.js';
import { webFetch, webSearch } from './web.js';
import { execSandboxed } from './sandbox.js';

/**
 * Definisi tool yang diekspos ke model (format function-calling OpenAI).
 * Semua endpoint kompatibel OpenAI (lapisan kompatibel Anthropic, lapisan kompatibel
 * OpenAI Gemini, OpenRouter, Groq, DeepSeek, Ollama, LM Studio) mengenali skema ini —
 * inilah fondasi "universal"-nya.
 *
 * Catatan: description ditulis untuk model, kualitasnya langsung memengaruhi
 * apakah model mau pakai tool ini dan bagaimana cara memakainya.
 */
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
 * Konversi pola glob sederhana menjadi RegExp.
 * Didukung: ** (lintas direktori), * (dalam satu segmen), ? (satu karakter),
 * serta escaping literal untuk karakter regex lainnya.
 *
 * @param {string} glob - pola glob (dukung tanda bintang ganda untuk lintas direktori,
 *                        bintang tunggal dalam satu segmen, dan tanda tanya satu karakter)
 * @returns {RegExp} regex ber-anchored ^...$ untuk dicocokkan ke path relatif
 */
function globToRegex(glob) {
  const segs = glob.split('/');
  let re = '';
  for (let i = 0; i < segs.length; i++) {
    const seg = segs[i];
    const last = i === segs.length - 1;
    if (seg === '**') {
      // '**' di akhir cocok apa saja; di tengah cocok nol atau lebih direktori
      re += last ? '.*' : '(?:[^/]+/)*';
    } else {
      for (const c of seg) {
        if (c === '*') re += '[^/]*';
        else if (c === '?') re += '[^/]';
        else re += c.replace(/[.+^${}()|[\]\\]/g, '\\$&');
      }
      if (!last) re += '/';
    }
  }
  return new RegExp(`^${re}$`);
}

/** Direktori yang dilewati walker: dependency pihak ketiga & metadata VCS. */
const SKIP_DIRS = new Set(['node_modules', '.git']);

/**
 * Jalan rekursif mengumpulkan path file relatif terhadap root.
 * Sinkron dan dibatasi (maxFiles) agar repositori raksasa tidak menggantung agent.
 *
 * @param {string} root   - direktori dasar (sudah di-resolve)
 * @param {number} maxFiles - batas keras jumlah file yang dikumpulkan
 * @returns {string[]} daftar path relatif ber-pemisah '/'
 */
function walkFiles(root, maxFiles = 5000) {
  const out = [];
  const visit = (dir, rel) => {
    if (out.length >= maxFiles) return;
    let entries;
    try {
      entries = readdirSync(dir, { withFileTypes: true });
    } catch { return; } // permission denied dll: lewati, jangan gagalkan seluruh walk
    for (const e of entries) {
      if (out.length >= maxFiles) return;
      const child = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) {
        if (!SKIP_DIRS.has(e.name) && !e.name.startsWith('.')) visit(path.join(dir, e.name), child);
      } else if (e.isFile()) {
        out.push(child);
      }
    }
  };
  visit(root, '');
  return out;
}

/**
 * Daftar hitam pola perintah berisiko tinggi.
 * Kena salah satu pola → perlu konfirmasi manual (tekan y di REPL,
 * butuh --yes di headless).
 * Prinsipnya "himpunan minimal konservatif": lebih baik terlewat (ditopang
 * konfirmasi manual) daripada salah menandai perintah normal dan memperlambat.
 *
 * Cakupan: delete rekursif / format / tulis disk langsung / shutdown /
 * fork bomb / chmod 777 seluruh disk / force push / pipe langsung eksekusi script remote
 */
const RISKY = /\brm\s+-[rf]|mkfs|dd\s+if=|shutdown|reboot|:\(\)\{|chmod\s+-R\s+777\s+\/|git\s+push\s+--force|git\s+reset\s+--hard|git\s+clean\s+-[a-z]*f|\bsudo\b|curl[^|]*\|\s*(ba)?sh/;

/**
 * Diff tingkat baris untuk preview konfirmasi (ala Gemini CLI).
 * LCS DP sederhana; hanya baris yang berubah yang ditampilkan, dibatasi maxLines.
 *
 * @param {string} oldText - isi sebelum
 * @param {string} newText - isi sesudah
 * @param {number} [maxLines] - batas baris diff yang ditampilkan
 * @returns {string|null} teks diff ('- old' / '+ new'), atau null kalau file
 *          terlalu besar untuk DP (caller memakai ringkasan sendiri)
 */
export function diffText(oldText, newText, maxLines = 40) {
  const a = oldText.split('\n');
  const b = newText.split('\n');
  if (a.length > 1500 || b.length > 1500) return null;
  const n = a.length, m = b.length;
  const dp = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
  for (let i = n - 1; i >= 0; i--)
    for (let j = m - 1; j >= 0; j--)
      dp[i][j] = a[i] === b[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
  const ops = [];
  let i = 0, j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) { i++; j++; }
    else if (dp[i + 1][j] >= dp[i][j + 1]) { ops.push(`- ${a[i++]}`); }
    else { ops.push(`+ ${b[j++]}`); }
  }
  while (i < n) ops.push(`- ${a[i++]}`);
  while (j < m) ops.push(`+ ${b[j++]}`);
  if (!ops.length) return '(no changes)';
  const shown = ops.slice(0, maxLines);
  return shown.join('\n') + (ops.length > shown.length ? `\n... (${ops.length - shown.length} more changed lines)` : '');
}

/**
 * Eksekusi satu tool call.
 * ASYNC: gate konfirmasi harus di-await — confirm() mengembalikan Promise
 * (REPL menunggu jawaban user di terminal). Versi sinkron lama membuat
 * `!confirm(...)` selalu false sehingga gate tembus tanpa pernah bertanya.
 *
 * @param {string} name   - nama tool (harus konsisten dengan yang didefinisikan di TOOL_DEFS)
 * @param {object} args   - objek parameter hasil parse JSON dari balasan model
 * @param {object} ctx    - konteks eksekusi
 * @param {string} ctx.cwd        - direktori dasar resolve path relatif
 * @param {Function} ctx.confirm  - callback konfirmasi risiko: terima teks prompt
 *                                  (boleh multiline, berisi diff), resolve true =
 *                                  izinkan / false = batalkan.
 * @returns {Promise<string>} hasil eksekusi tool (output sukses, pesan error, atau "CANCELLED by user")
 * @throws {Error} file tidak ada, path berupa direktori, dll — diserahkan ke pemanggil
 *                 untuk menentukan cara menyajikannya ke model
 */
export async function executeTool(name, args, {
  cwd,
  confirm,
  onBeforeWrite,
  allowPrivateWeb = false,
  mcp = null,
  sandbox = false,
}) {
  switch (name) {
    case 'read_file': {
      const p = path.resolve(cwd, args.path);
      const stat = statSync(p);
      // Lebih dari 256KB langsung menolak dibaca: konteks model terbatas,
      // memasukkan satu file raksasa akan membuat semua request berikutnya
      // kelebihan panjang. Sarankan user (model) pakai run_bash + head/tail.
      if (stat.size > 256 * 1024) return `[file too large: ${stat.size} bytes]`;
      return readFileSync(p, 'utf8');
    }
    case 'write_file': {
      const p = path.resolve(cwd, args.path);
      // Konfirmasi hanya untuk "menimpa file yang sudah ada": membuat file baru
      // adalah operasi frekuensi tinggi berisiko rendah, tidak perlu diberi gerbang.
      // Konten identik → tidak perlu tulis & tidak perlu tanya.
      let old = null;
      try { old = readFileSync(p, 'utf8'); } catch { /* file baru */ }
      if (old !== null && old === args.content) return `unchanged ${args.path} (content identical)`;
      if (old !== null) {
        const diff = diffText(old, args.content)
          ?? `(${old.split('\n').length} → ${args.content.split('\n').length} lines, too large for diff preview)`;
        if (!(await confirm(`Overwrite ${args.path}?\n${diff}`))) return 'CANCELLED by user';
      }
      onBeforeWrite?.(p);
      writeFileSync(p, args.content);
      return `wrote ${args.path} (${args.content.length} bytes)`;
    }
    case 'list_dir': {
      const p = path.resolve(cwd, args.path);
      const entries = readdirSync(p, { withFileTypes: true });
      // Dipotong ke 200 entri: direktori seperti node_modules bisa berisi puluhan ribu entri,
      // mengembalikan semuanya sia-sia memakan konteks dan memperlambat respons.
      return entries
        .slice(0, 200)
        .map((e) => `${e.isDirectory() ? 'd' : '-'} ${e.name}`)
        .join('\n') || '(empty)';
    }
    case 'edit_file': {
      const p = path.resolve(cwd, args.path);
      const src = readFileSync(p, 'utf8');
      const count = src.split(args.old_string).length - 1;
      if (count === 0) {
        // Jangan gagalkan proses: pesan yang jelas supaya model bisa membaca ulang
        // file dan mencoba ulang dengan old_string yang persis.
        return `ERROR: old_string not found in ${args.path}. Read the file again and copy the text exactly, including whitespace.`;
      }
      if (count > 1 && !args.replace_all) {
        return `ERROR: old_string occurs ${count} times in ${args.path}. Add surrounding context to make it unique, or set replace_all=true.`;
      }
      const next = args.replace_all && count > 1
        ? src.replaceAll(args.old_string, args.new_string)
        : src.replace(args.old_string, args.new_string);
      // Preview diff sebelum menulis: user melihat persis apa yang berubah
      // (ala Gemini CLI), menolak = tidak ada efek samping.
      const diff = diffText(src, next)
        ?? `(${src.split('\n').length} → ${next.split('\n').length} lines, too large for diff preview)`;
      if (!(await confirm(`Edit ${args.path}?\n${diff}`))) return 'CANCELLED by user';
      onBeforeWrite?.(p);
      writeFileSync(p, next);
      return `edited ${args.path} (${count} occurrence${count > 1 ? 's' : ''} replaced)`;
    }
    case 'glob': {
      const base = path.resolve(cwd, args.path ?? '.');
      const re = globToRegex(args.pattern);
      const files = walkFiles(base);
      const hits = files.filter((f) => re.test(f));
      if (!hits.length) return '(no matches)';
      const shown = hits.slice(0, 200);
      return shown.join('\n') + (hits.length > shown.length ? `\n(...${hits.length - shown.length} more)` : '');
    }
    case 'grep': {
      const target = path.resolve(cwd, args.path ?? '.');
      const re = new RegExp(args.pattern); // invalid regex → throw, ditangkap pemanggil
      // File tunggal atau direktori: kalau file, cukup scan satu berkas.
      const stat = statSync(target);
      const files = stat.isFile() ? [target] : walkFiles(target);
      const nameRe = args.include ? globToRegex(args.include) : null;
      const lines = [];
      for (const f of files) {
        if (nameRe && !nameRe.test(path.basename(f))) continue;
        let content;
        try {
          content = readFileSync(path.resolve(target, f), 'utf8');
        } catch { continue; } // binary / unreadable: lewati
        const arr = content.split('\n');
        for (let i = 0; i < arr.length && lines.length < 200; i++) {
          if (re.test(arr[i])) lines.push(`${f}:${i + 1}: ${arr[i].slice(0, 200)}`);
        }
        if (lines.length >= 200) break;
      }
      return lines.join('\n') || '(no matches)';
    }
    case 'run_bash': {
      // Perintah berisiko melewati gerbang konfirmasi dulu. Catatan: walaupun ditolak
      // tetap mengembalikan string (bukan throw exception), agar model tahu
      // "user menolak perintah ini" dan bisa menyesuaikan strategi.
      if (RISKY.test(args.command) && !(await confirm(`Run risky command?\n  $ ${args.command}`))) {
        return 'CANCELLED by user';
      }
      if (sandbox) {
        return execSandboxed(args.command, { cwd, timeout: 60_000, maxBuffer: 1024 * 1024 });
      }
      try {
        const out = execSync(args.command, {
          cwd,
          encoding: 'utf8',
          timeout: 60_000,          // batas keras 60 detik per command: mencegah model
                                    // menjalankan perintah interaktif yang menggantung seluruh agent
          maxBuffer: 1024 * 1024,   // batas output 1MB: mencegah cat log raksasa membuat memori meledak
          stdio: ['ignore', 'pipe', 'pipe'], // stdin ditutup: perintah interaktif langsung EOF, tidak menunggu input
        });
        return out || '(no output)';
      } catch (err) {
        // Exit code bukan nol: stdout/stderr biasanya berisi pesan error yang dibutuhkan
        // model, dikirim balik semuanya.
        const o = err.stdout || '';
        const e = err.stderr || '';
        return `exit ${err.status ?? '?'}\n${o}${e}`.trim() || String(err.message);
      }
    }
    case 'skill': {
      // Skill tidak dikenal: kembalikan daftar nama valid, jangan sekadar "not found" —
      // model biasanya salah ketik atau memakai nama folder alih-alih `name` frontmatter.
      const body = loadSkill(cwd, args.name);
      if (body === null) {
        const names = discoverSkills(cwd).map((s) => s.name);
        return names.length
          ? `ERROR: unknown skill "${args.name}". Available: ${names.join(', ')}`
          : 'ERROR: no skills found. Create skills/<name>/SKILL.md or ~/.config/agentcli/skills/<name>/SKILL.md.';
      }
      return body.trim() || `(skill "${args.name}" is empty)`;
    }
    case 'web_fetch': {
      return await webFetch(args.url, {
        maxChars: args.max_chars ?? 20_000,
        allowPrivate: allowPrivateWeb,
      });
    }
    case 'web_search': {
      return await webSearch(args.query, {
        maxResults: args.max_results ?? 5,
        allowPrivate: allowPrivateWeb,
      });
    }
    default:
      if (mcp?.isMcpTool(name)) {
        return await mcp.callTool(name, args);
      }
      // Nama tool halusinasi model: kembalikan secara eksplisit, jangan gagal diam-diam,
      // agar model bisa beralih ke tool yang benar-benar ada.
      return `unknown tool: ${name}`;
  }
}
