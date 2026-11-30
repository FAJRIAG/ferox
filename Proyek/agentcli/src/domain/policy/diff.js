/**
 * Domain Policy — diff baris berbasis LCS untuk preview konfirmasi file.
 */

/**
 * Hitung diff tingkat baris antara teks lama dan baru.
 *
 * @param {string} oldText
 * @param {string} newText
 * @param {number} [maxLines=40]
 * @returns {string|null} teks diff ('- old' / '+ new'), atau null jika terlalu besar untuk DP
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
