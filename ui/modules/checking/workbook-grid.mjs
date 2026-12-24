/** @param {number} c */
export function xlCol(c) { let s = ""; c++; while (c > 0) { const r = (c - 1) % 26; s = String.fromCharCode(65 + r) + s; c = Math.floor((c - 1) / 26); } return s; }
/** @param {number} c @param {number} r */
export function xlRef(c, r) { return xlCol(c) + r; }
/** @param {string} ref */
export function xlPos(ref) {
  const m = /^([A-Z]+)(\d+)$/i.exec(ref) || ["", "A", "1"];
  let c = 0; for (const ch of m[1].toUpperCase()) c = c * 26 + ch.charCodeAt(0) - 64;
  return { c: c - 1, r: +m[2] };
}

/**
 * Ограничиваем слияния видимой областью; скрытая строка не увеличивает rowspan.
 * @param {readonly string[]} merges @param {number} cols @param {number} rows
 * @param {Readonly<Record<number, number>>} heights
 */
export function xlPreviewMerges(merges, cols, rows, heights) {
  const covered = new Uint8Array(cols * rows);
  /** @type {Record<string, {cs: number, rs: number}>} */
  const spans = {};
  const visible = [0];
  for (let r = 1; r <= rows; r++) visible[r] = visible[r - 1] + (heights[r] === 0 ? 0 : 1);
  let budget = covered.length * 2;
  for (const ref of merges) {
    const pair = /^([a-z]{1,3}[1-9]\d{0,6}):([a-z]{1,3}[1-9]\d{0,6})$/i.exec(ref);
    if (!pair) continue;
    const first = xlPos(pair[1]), last = xlPos(pair[2]);
    const right = Math.min(last.c, cols - 1), bottom = Math.min(last.r, rows);
    if (right < first.c || bottom < first.r || heights[first.r] === 0) continue;
    const cs = right - first.c + 1, rs = visible[bottom] - visible[first.r - 1];
    if (cs === 1 && rs === 1) continue;
    budget -= cs * (bottom - first.r + 1);
    if (budget < 0) break;
    let overlaps = false;
    for (let r = first.r; r <= bottom && !overlaps; r++) {
      const start = (r - 1) * cols + first.c;
      overlaps = covered.subarray(start, start + cs).some((cell) => cell !== 0);
    }
    if (overlaps) continue;
    for (let r = first.r; r <= bottom; r++) {
      const start = (r - 1) * cols + first.c;
      covered.fill(2, start, start + cs);
    }
    covered[(first.r - 1) * cols + first.c] = 1;
    spans[xlRef(first.c, first.r)] = { cs, rs };
  }
  return { covered, spans };
}
