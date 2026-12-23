// Coverage per crate and per web app, from the reports of cargo llvm-cov and vitest.

// Test code, judged inside src/ only (there is a portal called "tests"): tests.rs, ai_tests.rs, tests/..., it.rs, testing.rs.
const TEST_FILE = /\/src\/(.*\/)?((\w+_)?tests|it|testing)(\.rs$|\/)/;
// A portal's crate is its id, a worker's "worker-<id>" (core/platform/workers/<id>).
const crateOf = (path) => {
  const p = path.replaceAll('\\', '/');
  const worker = /\/core\/platform\/workers\/([^/]+)\/src\//.exec(p)?.[1];
  if (worker) return `worker-${worker}`;
  return /\/core\/platform\/portals\/([^/]+)\/server\/src\//.exec(p)?.[1] ?? (/\/core\/platform\/engine\/src\//.test(p) ? 'engine' : null);
};

/** Lines per crate of `units`; a crate's own tests and other crates it ran through do not count. */
export function rustUnits(report, units) {
  const out = {};
  for (const file of report.data[0].files) {
    const crate = crateOf(file.filename);
    if (!units.includes(crate) || TEST_FILE.test(file.filename.replaceAll('\\', '/'))) continue;
    const sum = (out[`rust/${crate}`] ??= { covered: 0, total: 0 });
    sum.covered += file.summary.lines.covered;
    sum.total += file.summary.lines.count;
  }
  return out;
}

/** Passed tests per crate from the output of `cargo test`. */
export function testsPassed(log) {
  const out = {};
  let crate = null;
  // cargo writes colours in CI.
  for (const line of log.replace(/\u001b\[[0-9;]*m/g, '').split('\n')) {
    const bin = /Running .*[\\/](?:portal_(\w+?)|(worker_\w+?))-[0-9a-f]{16}/.exec(line);
    if (bin) crate = bin[1] ?? bin[2].replaceAll('_', '-');
    const passed = /^test result: \w+\. (\d+) passed/.exec(line);
    if (passed && crate) out[crate] = (out[crate] ?? 0) + Number(passed[1]);
  }
  return out;
}

export function belowFloor(units, floors) {
  return Object.entries(units)
    .map(([name, u]) => ({ name, percent: Math.floor((u.covered / u.total) * 10000) / 100, floor: floors[name.split('/')[1]] ?? 0 }))
    .filter((u) => u.percent < u.floor);
}
