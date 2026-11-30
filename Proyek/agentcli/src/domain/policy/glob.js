/**
 * Domain Policy — matcher glob zero-dependency (`**`, `*`, `?`).
 */

/**
 * Konversi pola glob menjadi RegExp ber-anchor `^...$`.
 *
 * @param {string} glob
 * @returns {RegExp}
 */
export function globToRegex(glob) {
  const segs = glob.split('/');
  let re = '';
  for (let i = 0; i < segs.length; i++) {
    const seg = segs[i];
    const last = i === segs.length - 1;
    if (seg === '**') {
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
