// Duplicated code per area and for the whole repo, measured with jscpd (pinned below, run through npx).
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';

export const JSCPD = 'jscpd@4.0.5';
export const SCAN_PATHS = ['core/platform', 'core/portal', 'core/dashapp/server/src', 'core/dashapp/website/src', 'core/ci'];
const SOURCE = /\.(tsx?|jsx?|mjs|rs)$/;
/** Tests and generated files: a repeated test set-up is not product code. */
const SKIP = /(^|\/)(tests?|it|e2e|fixtures?|dist|target|coverage|node_modules)\/|\.(test|spec|stories|config)\.|(^|\/)(tests|it|fixtures|testing|main)\.(rs|tsx?)$/;

export const counts = (file) => SOURCE.test(file) && !SKIP.test(file);

/** The unit the gate counts: a portal, the engine, the shared UI, or another top folder. */
export function areaOf(file) {
  const p = file.split('/');
  if (p[1] === 'platform') return p[2] === 'portals' ? `portals/${p[3]}` : p[2];
  return p[1];
}

/** Both halves of a clone are duplicated code; line numbers go into a set, so three copies count no line twice. */
export function linesByArea(duplicates) {
  const files = new Map();
  for (const clone of duplicates) {
    for (const side of [clone.firstFile, clone.secondFile]) {
      const file = side.name.replaceAll('\\', '/');
      const lines = files.get(file) ?? new Set();
      for (let n = side.start; n <= side.end; n += 1) lines.add(n);
      files.set(file, lines);
    }
  }
  const areas = {};
  for (const [file, lines] of files) areas[areaOf(file)] = (areas[areaOf(file)] ?? 0) + lines.size;
  return Object.fromEntries(Object.entries(areas).sort(([a], [b]) => a.localeCompare(b)));
}

/** Areas with more duplicated lines than they had. One that the baseline does not know is new and may have none... */
export function regressions(areas, baseline) {
  return Object.entries(areas)
    .map(([area, now]) => ({ area, now, was: baseline.areas[area] ?? 0 }))
    .filter((r) => r.now > r.was)
    .sort((a, b) => b.now - b.was - (a.now - a.was));
}

/** The text without its imports: two files that use the same libraries repeat no code. Every line keeps its number. */
export function withoutImports(file, text) {
  const imports = file.endsWith('.rs') ? /^(?:pub(?:\([^)]*\))? )?use [^;]*;/gm : /^import (?:[^;'"]*? from )?['"][^'"\n]*['"];?/gm;
  return text.replace(imports, (found) => found.replace(/[^\n]/g, ''));
}

/** The tracked files with LF ends in a folder of their own, so Windows and CI measure the same. */
function corpus(root) {
  const dir = mkdtempSync(join(tmpdir(), 'dup-src-'));
  const listed = execFileSync('git', ['ls-files', '-z', '--', ...SCAN_PATHS], { cwd: root, maxBuffer: 1 << 28 }).toString();
  for (const file of listed.split('\0').filter((f) => f && counts(f))) {
    let text;
    try {
      text = readFileSync(join(root, file), 'utf8');
    } catch {
      continue; // deleted in the working tree
    }
    mkdirSync(dirname(join(dir, file)), { recursive: true });
    writeFileSync(join(dir, file), withoutImports(file, text.replaceAll('\r\n', '\n')));
  }
  return dir;
}

export function measure(root) {
  const dir = corpus(root);
  const out = mkdtempSync(join(tmpdir(), 'dup-out-'));
  try {
    execFileSync('npx', ['--yes', JSCPD, '.', '--min-lines', '10', '--min-tokens', '90', '--max-size', '500kb', '--max-lines', '5000',
      '--format', 'typescript,tsx,javascript,jsx,rust', '--reporters', 'json', '--output', `"${out}"`, '--silent', '--noSymlinks'],
    { cwd: dir, stdio: ['ignore', 'ignore', 'inherit'], shell: true, maxBuffer: 1 << 28 });
    const report = JSON.parse(readFileSync(join(out, 'jscpd-report.json'), 'utf8'));
    const at = (side) => `${side.name.replaceAll('\\', '/')}:${side.start}`;
    const { lines = 0, duplicatedLines = 0, percentage = 0, sources = 0 } = report.statistics.total;
    return {
      areas: linesByArea(report.duplicates),
      total: { lines, duplicatedLines, sources, percent: Number(percentage.toFixed(2)) },
      clones: report.duplicates.map((c) => ({ lines: c.lines, a: at(c.firstFile), b: at(c.secondFile) }))
        .sort((x, y) => y.lines - x.lines),
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
    rmSync(out, { recursive: true, force: true });
  }
}
