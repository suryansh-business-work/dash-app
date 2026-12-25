// Reads the few things scripts need from a portal's Rust: its constants, and what its small `fn bindings()` returns.
// Such a function only builds a list of texts (arrays, iterators, closures and format!), so it is turned into
// JavaScript, word by word, and run. Anything it cannot read is an error, never a guess.
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import vm from 'node:vm';

const TOKEN = /\/\/[^\n]*|\/\*[\s\S]*?\*\/|r(#*)"[\s\S]*?"\1|"(?:\\[\s\S]|[^"\\])*"|'(?:\\.[^']*|[^'\\])'|'\w+|(?:\w+)(?:::\w+)*!?|::|=>|->|\|\||&&|\s+|./gu;
const OPEN = { '(': ')', '[': ']', '{': '}' };
const isPath = (t) => /^[A-Za-z_][\w:]*$/.test(t ?? '');

/** The words of a Rust text, without spaces, comments and lifetimes. */
export const tokens = (text) => (text.match(TOKEN) ?? []).filter((t) => !/^(\s|\/\/|\/\*|'\w+$)/.test(t));

/** Where the bracket opened at `i` closes. */
export function closing(t, i) {
  for (let depth = 0, j = i; j < t.length; j++) {
    if (t[j] in OPEN) depth++;
    else if ([')', ']', '}'].includes(t[j]) && --depth === 0) return j;
  }
  throw new Error('a bracket never closes');
}

/** Splits at `mark` outside brackets. */
export function split(t, mark) {
  const parts = [[]];
  for (let i = 0; i < t.length; i++) {
    if (t[i] in OPEN) { const end = closing(t, i); parts.at(-1).push(...t.slice(i, end + 1)); i = end; }
    else if (t[i] === mark) parts.push([]);
    else parts.at(-1).push(t[i]);
  }
  return parts;
}

const textOf = (token) => (token.startsWith('r') ? token.replace(/^r#*"|"#*$/g, '') : JSON.parse(token.replace(/\\\n\s*/g, '')));
const quoted = (token) => token !== undefined && /^(r#*)?"/.test(token);
const pattern = (t) => t.filter((x) => !['&', 'mut', 'ref'].includes(x)).map((x) => ({ '(': '[', ')': ']', _: `_${++blanks}` })[x] ?? x).join('');
let blanks = 0;

/** The fields of `Source { on: "x", ..REST }`; what they say wins over REST. */
const fields = (parts, locals) => [...parts].sort((a, b) => (b[0] === '.') - (a[0] === '.')).map((p) => {
  if (p[0] === '.') return `...${js(p.slice(2), locals)}`;
  const at = p.indexOf(':');
  return `${p[0]}:${js(at < 0 ? p : p.slice(at + 1), locals)}`;
}).join(',');

/** One Rust expression as JavaScript. `$` finds constants and functions; `locals` are the names bound so far. */
function js(t, locals) {
  let out = '';
  for (let i = 0; i < t.length; i++) {
    const x = t[i];
    const prev = t[i - 1];
    const value = prev === undefined || /^[([{,;=|&*!]$|^(=>|return|vec!)$/.test(prev);
    if (x === 'format!') {
      const end = closing(t, i + 1);
      const [first, ...rest] = split(t.slice(i + 2, end), ',').filter((p) => p.length);
      const args = rest.map((p) => js(p, locals));
      const parts = textOf(first[0]).split(/\{(\w*)\}/).map((p, n) => (n % 2 ? (p ? js([p], locals) : args.shift()) : JSON.stringify(p)));
      out += `[${parts.join(',')}].join("")`;
      i = end;
    } else if (quoted(x)) out += JSON.stringify(textOf(x));
    else if (x === 'vec!' || x === 'mut' || x === '&' || x === 'move' || (x === '*' && value)) continue;
    else if (x === '|' && value) {
      const end = t.indexOf('|', i + 1);
      const params = split(t.slice(i + 1, end), ',').map((p) => pattern(split(p, ':')[0]));
      out += `((${params.join(',')})=>`;
      const known = new Set([...locals, ...params.join(',').match(/\w+/g) ?? []]);
      const body = split(t.slice(end + 1), ',')[0];
      out += body[0] === '{' ? `{${block(body.slice(1, closing(body, 0)), known)}})` : `(${js(body, known)}))`;
      i = end + body.length;
    } else if (x in OPEN) {
      const end = closing(t, i);
      const inner = t.slice(i + 1, end);
      const parts = split(inner, ',').filter((p) => p.length);
      if (x === '(' && value && parts.length > 1) out += `[${parts.map((p) => js(p, locals)).join(',')}]`;
      else if (x === '{') out += `({${fields(parts, locals)}})`;
      else out += x + parts.map((p) => js(p, locals)).join(',') + OPEN[x];
      i = end;
    } else if (x === '.' && /^\d+$/.test(t[i + 1] ?? '')) { out += `[${t[i + 1]}]`; i++; }
    else if (isPath(x) && prev !== '.' && !locals.has(x)) {
      if (t[i + 1] === '{') continue; // `Source { … }` is its fields
      out += /^(true|false|return)$/.test(x) ? `${x} ` : `$(${JSON.stringify(x)})`;
    } else out += x;
  }
  return out;
}

/** The body of a function: `let`s and calls, then the value. */
function block(t, locals) {
  const known = new Set(locals);
  const lines = split(t, ';');
  return lines.map((line, i) => {
    if (line[0] !== 'let') return line.length ? `${i === lines.length - 1 ? 'return ' : ''}${js(line, known)};` : '';
    const at = line.indexOf('=');
    const name = pattern(split(line.slice(1, at), ':')[0]);
    const made = js(line.slice(at + 1), known);
    for (const n of name.match(/\w+/g)) known.add(n);
    return `let ${name}=${made};`;
  }).join('');
}

// What Rust calls these things, on JavaScript's lists and texts.
const NAMES = `
  const same = ['iter', 'into_iter', 'collect', 'to_vec', 'to_owned', 'to_string', 'into', 'cloned', 'copied', 'as_str'];
  for (const kind of [Array, String]) for (const n of same) Object.defineProperty(kind.prototype, n, { value() { return kind === String ? String(this) : this; } });
  const add = (n, value) => Object.defineProperty(Array.prototype, n, { value });
  add('flat_map', function (f) { return this.flatMap((x) => f(x)); });
  add('chain', function (more) { return this.concat(more); });
  add('extend', function (more) { this.push(...more); });
`;

/** The Rust of a folder: `files` by name without `.rs`, tests left out. `libs` are other crates by name. */
export function crate(dir, libs = {}) {
  const files = new Map();
  for (const name of readdirSync(dir, { recursive: true }).map(String).sort()) {
    if (!name.endsWith('.rs') || /(^|\/)(tests?|tests?_\w+|\w+_tests?|fakes|it|testing)(\.rs|\/)/.test(name)) continue;
    const text = readFileSync(join(dir, name), 'utf8').replace(/^#\[cfg\(test\)\]\s*(pub(\(\w+\))? )?mod \w+ \{[\s\S]*?^\}/gm, '');
    files.set(name.replace(/(\/mod)?\.rs$/, ''), { text, words: tokens(text) });
  }
  return source(files, libs);
}

/** As `crate`, from files that are read already. */
export function source(files, libs = {}) {
  const context = vm.createContext({});
  vm.runInContext(NAMES, context);
  const consts = new Map(); // name -> [{ file, words }]
  for (const [file, { words }] of files) {
    words.forEach((w, i) => {
      if (!['const', 'static'].includes(w) || !/^[A-Z][A-Z0-9_]*$/.test(words[i + 1]) || words[i + 2] !== ':') return;
      const to = (mark, from) => {
        let n = from;
        while (n < words.length && words[n] !== mark) n = words[n] in OPEN ? closing(words, n) + 1 : n + 1;
        return n;
      };
      const at = to('=', i);
      consts.set(words[i + 1], [...consts.get(words[i + 1]) ?? [], { file, words: words.slice(at + 1, to(';', at)) }]);
    });
  }
  const functionAt = (file, name) => {
    const words = files.get(file)?.words ?? [];
    const i = words.findIndex((w, n) => w === 'fn' && words[n + 1] === name);
    if (i < 0) return undefined;
    const open = words.indexOf('{', i);
    return { file, words: words.slice(open + 1, closing(words, open)) };
  };
  const matches = (file, module) => file === module || file.endsWith(`/${module}`);

  /** Finds `name` or `some::path::name` as seen from `file`. */
  function find(path, file) {
    const steps = path.split('::').filter((s) => !['crate', 'self', 'super'].includes(s));
    let name = steps.pop();
    const renamed = new RegExp(`(\\w+) as ${name}\\b`).exec(files.get(file)?.text ?? '');
    if (renamed) [, name] = renamed;
    if (/^(to_owned|from|into|new|to_string|clone)$/.test(name)) return { value: (x) => x };
    if (steps[0] in libs) return { lib: libs[steps[0]], path: [...steps.slice(1), name].join('::') };
    const upper = /^[A-Z]/.test(name);
    const all = upper ? consts.get(name) ?? [] : [...files.keys()].map((f) => functionAt(f, name)).filter(Boolean);
    if (steps.length) {
      const found = all.find((c) => matches(c.file, steps.join('/')) || c.file === steps.join('_') || matches(c.file, steps.at(-1)));
      if (found) return found;
      const module = [...files.keys()].find((f) => matches(f, steps.at(-1)));
      if (module && module !== file) return find(name, module); // `pub use points::bindings`
    } else {
      const own = all.find((c) => c.file === file) ?? (all.length === 1 ? all[0] : undefined);
      if (own) return own;
    }
    const uses = (files.get(file)?.text.match(/^\s*(pub )?use [\s\S]*?;/gm) ?? []).filter((u) => new RegExp(`\\b${steps[0] ?? name}\\b`).test(u));
    const used = uses.join(' ').match(/\w+/g) ?? [];
    for (const [lib, known] of Object.entries(libs)) {
      const module = used.includes(lib) && [...known.files.keys()].find((f) => used.includes(f) && known.has(name, f));
      if (module) return { lib: known, path: `${module}::${name}` };
    }
    return all.find((c) => used.includes(c.file.split('/').at(-1)));
  }

  const kept = new Map();
  /** What a constant is, or a function to call; undefined when there is none. */
  function value(path, file) {
    const key = `${file} ${path}`;
    if (!kept.has(key)) kept.set(key, read(path, file));
    return kept.get(key);
  }
  function read(path, file) {
    const found = find(path, file);
    if (!found) return undefined;
    if (found.value) return found.value;
    if (found.lib) return found.lib.value(found.path);
    const $ = (p) => value(p, found.file);
    if (/^[A-Z]/.test(path.split('::').at(-1))) return run(`return ${js(found.words, new Set())}`, $);
    return () => run(block(found.words, new Set()), $);
  }
  const run = (code, $) => vm.runInContext(`(function ($) { ${code} })`, context)($);
  return { files, value, has: (name, file) => (consts.get(name) ?? []).some((c) => c.file === file) || Boolean(functionAt(file, name)), functionAt };
}
