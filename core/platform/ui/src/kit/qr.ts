/**
 * QR codes (ISO/IEC 18004): bytes, medium error correction, versions 1 to 10 (up to 213 characters).
 * Made in the browser, so no text goes to another service.
 */

/** Per version: error correction bytes of a block, and the number of blocks. */
const BLOCKS: Array<[number, number]> = [[10, 1], [16, 1], [26, 1], [18, 2], [24, 2], [16, 4], [18, 4], [22, 4], [22, 5], [26, 5]];
/** Every byte of a version, data and error correction. */
const TOTAL = [26, 44, 70, 100, 134, 172, 196, 242, 292, 346];
const ALIGN = [[], [6, 18], [6, 22], [6, 26], [6, 30], [6, 34], [6, 22, 38], [6, 24, 42], [6, 26, 46], [6, 28, 50]];

const dataBytes = (v: number) => TOTAL[v]! - BLOCKS[v]![0] * BLOCKS[v]![1];

/** Multiplies in the field the error correction counts in. */
function times(a: number, b: number): number {
  let z = 0;
  for (let i = 7; i >= 0; i -= 1) {
    z = (z << 1) ^ ((z >>> 7) * 0x11d);
    z ^= ((b >>> i) & 1) * a;
  }
  return z;
}

function divisor(degree: number): number[] {
  const out: number[] = Array.from({ length: degree }, (_, i) => Number(i === degree - 1));
  let root = 1;
  for (let i = 0; i < degree; i += 1) {
    for (let j = 0; j < degree; j += 1) out[j] = times(out[j]!, root) ^ (out[j + 1] ?? 0);
    root = times(root, 2);
  }
  return out;
}

function remainder(data: number[], by: number[]): number[] {
  const out = by.map(() => 0);
  for (const b of data) {
    const factor = b ^ out.shift()!;
    out.push(0);
    by.forEach((c, i) => { out[i] = out[i]! ^ times(c, factor); });
  }
  return out;
}

/** The text as the version's bytes: header, data, padding, then blocks with their error correction, interleaved. */
function codewords(bytes: Uint8Array, v: number): number[] {
  const bits: number[] = [];
  const add = (value: number, n: number) => { for (let i = n - 1; i >= 0; i -= 1) bits.push((value >>> i) & 1); };
  add(4, 4);
  add(bytes.length, v < 9 ? 8 : 16);
  bytes.forEach((b) => add(b, 8));
  const room = dataBytes(v);
  add(0, Math.min(4, room * 8 - bits.length));
  add(0, (8 - (bits.length % 8)) % 8);
  const data = Array.from({ length: bits.length / 8 }, (_, i) => bits.slice(i * 8, i * 8 + 8).reduce((n, b) => n * 2 + b, 0));
  for (let pad = 0xec; data.length < room; pad ^= 0xec ^ 0x11) data.push(pad);

  const [ecc, count] = BLOCKS[v]!;
  const short = Math.floor(room / count);
  const long = room % count;
  const by = divisor(ecc);
  const blocks: number[][] = [];
  for (let i = 0, at = 0; i < count; i += 1) {
    const size = short + (i >= count - long ? 1 : 0);
    blocks.push(data.slice(at, at + size));
    at += size;
  }
  const checks = blocks.map((b) => remainder(b, by));
  const weave = (rows: number[][], n: number) => Array.from({ length: n }, (_, i) => rows.flatMap((r) => (i < r.length ? [r[i]!] : []))).flat();
  return [...weave(blocks, short + 1), ...weave(checks, ecc)];
}

const MASKS: Array<(x: number, y: number) => number> = [
  (x, y) => (x + y) % 2, (_, y) => y % 2, (x) => x % 3, (x, y) => (x + y) % 3, (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2,
  (x, y) => ((x * y) % 2) + ((x * y) % 3), (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2, (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2,
];

/** How hard a pattern is to read: long runs, squares of one colour, finder look-alikes, and too dark or too light. */
function penalty(m: boolean[][]): number {
  const n = m.length;
  let score = 0;
  let dark = 0;
  const lines = [...m, ...m.map((_, x) => m.map((r) => r[x]!))];
  for (const line of lines) {
    let run = 0;
    line.forEach((c, i) => {
      run = i > 0 && c === line[i - 1] ? run + 1 : 1;
      if (run === 5) score += 3;
      else if (run > 5) score += 1;
    });
    const text = line.map(Number).join('');
    for (const bad of ['10111010000', '00001011101']) for (let at = text.indexOf(bad); at >= 0; at = text.indexOf(bad, at + 1)) score += 40;
  }
  for (let y = 0; y < n; y += 1) {
    for (let x = 0; x < n; x += 1) {
      dark += Number(m[y]![x]);
      if (x + 1 < n && y + 1 < n && m[y]![x] === m[y]![x + 1] && m[y]![x] === m[y + 1]![x] && m[y]![x] === m[y + 1]![x + 1]) score += 3;
    }
  }
  return score + Math.floor(Math.abs((dark * 20) / (n * n) - 10)) * 10;
}

/** The squares of the code, row by row; true is dark. Throws when the text is too long. */
export function qr(text: string): boolean[][] {
  const bytes = new TextEncoder().encode(text);
  const v = TOTAL.findIndex((_, i) => bytes.length + (i < 9 ? 2 : 3) <= dataBytes(i));
  if (v < 0) throw new Error('This text is too long for a QR code.');
  const n = 21 + v * 4;
  const m: boolean[][] = Array.from({ length: n }, () => Array<boolean>(n).fill(false));
  const fixed: boolean[][] = Array.from({ length: n }, () => Array<boolean>(n).fill(false));
  const set = (x: number, y: number, dark: boolean) => {
    if (x < 0 || y < 0 || x >= n || y >= n) return;
    m[y]![x] = dark;
    fixed[y]![x] = true;
  };
  const square = (cx: number, cy: number, r: number, light: number[]) => {
    for (let y = -r; y <= r; y += 1) for (let x = -r; x <= r; x += 1) set(cx + x, cy + y, !light.includes(Math.max(Math.abs(x), Math.abs(y))));
  };
  for (let i = 0; i < n; i += 1) {
    set(6, i, i % 2 === 0);
    set(i, 6, i % 2 === 0);
  }
  for (const [x, y] of [[3, 3], [n - 4, 3], [3, n - 4]] as const) square(x, y, 4, [2, 4]);
  const centres = ALIGN[v]!;
  const last = centres.length - 1;
  centres.forEach((x, i) => centres.forEach((y, j) => {
    if (!(i === 0 && j === 0) && !(i === 0 && j === last) && !(i === last && j === 0)) square(x, y, 2, [1]);
  }));

  const format = (mask: number) => {
    let rest = mask;
    for (let i = 0; i < 10; i += 1) rest = (rest << 1) ^ ((rest >>> 9) * 0x537);
    const bits = ((mask << 10) | rest) ^ 0x5412;
    const bit = (i: number) => ((bits >>> i) & 1) === 1;
    for (let i = 0; i < 6; i += 1) set(8, i, bit(i));
    set(8, 7, bit(6));
    set(8, 8, bit(7));
    set(7, 8, bit(8));
    for (let i = 9; i < 15; i += 1) set(14 - i, 8, bit(i));
    for (let i = 0; i < 8; i += 1) set(n - 1 - i, 8, bit(i));
    for (let i = 8; i < 15; i += 1) set(8, n - 15 + i, bit(i));
    set(8, n - 8, true);
  };
  format(0);
  if (v >= 6) {
    let rest = v + 1;
    for (let i = 0; i < 12; i += 1) rest = (rest << 1) ^ ((rest >>> 11) * 0x1f25);
    const bits = ((v + 1) << 12) | rest;
    for (let i = 0; i < 18; i += 1) {
      const dark = ((bits >>> i) & 1) === 1;
      set(n - 11 + (i % 3), Math.floor(i / 3), dark);
      set(Math.floor(i / 3), n - 11 + (i % 3), dark);
    }
  }

  const words = codewords(bytes, v);
  let at = 0;
  for (let right = n - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    for (let step = 0; step < n; step += 1) {
      const up = ((right + 1) & 2) === 0;
      const y = up ? n - 1 - step : step;
      for (const x of [right, right - 1]) {
        if (fixed[y]![x]) continue;
        m[y]![x] = (((words[at >>> 3] ?? 0) >>> (7 - (at & 7))) & 1) === 1;
        at += 1;
      }
    }
  }

  const masked = (mask: number) => m.map((r, y) => r.map((c, x) => (fixed[y]![x] ? c : c !== (MASKS[mask]!(x, y) === 0))));
  const tries = MASKS.map((_, mask) => {
    format(mask);
    const pattern = masked(mask);
    return { pattern, score: penalty(pattern) };
  });
  return tries.reduce((best, t) => (t.score < best.score ? t : best)).pattern;
}

/** The code as one line to draw, in a square of `size`: with the empty border scanners need. */
export function qrPath(text: string): { size: number; path: string } {
  const m = qr(text);
  return { size: m.length + 8, path: m.flatMap((r, y) => r.flatMap((c, x) => (c ? [`M${x + 4} ${y + 4}h1v1h-1z`] : []))).join('') };
}

/** The code as a picture to download: black on white. */
export function qrSvg(text: string): string {
  const { size: n, path } = qrPath(text);
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${n} ${n}" width="${n * 10}" height="${n * 10}" shape-rendering="crispEdges"><path fill="#fff" d="M0 0h${n}v${n}H0z"/><path d="${path}"/></svg>`;
}
