// The event catalogue: what every portal and worker sends and hears, read from portal.json and from the Rust.
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { closing, crate, split, tokens } from './rust.mjs';

export const ACTIONS = ['created', 'updated', 'deleted', 'restored'];

/** What the engine sends for any portal, as `<portal>.<name>`. */
export const ENGINE_SENDS = {
  'files.created': 'A file was added', 'files.updated': 'A file was put on a record or taken off', 'files.deleted': 'A file is gone',
  'option-lists.updated': 'The organization changed a list of choices',
  'member-access.updated': 'What a person may do in the portal changed',
  'board-links.*': 'A dashboard was shared by link, or no longer',
  'usage.created': 'Which pages people opened', 'presence.snapshot': 'Who is here now',
  'person-languages.updated': 'A person chose a language', 'tours-seen.updated': 'A person took the first tour',
  'ai-requests.created': 'Asks Integrations for an AI answer', 'lookup-requests.created': 'Asks Integrations to look something up',
  'connection-requests.created': 'Asks Integrations to do something with a connected service',
  'payment-requests.created': 'Asks Integrations for a page to pay on',
  'record-action-results.created': 'What became of a change Workflows asked for',
  'mcp-calls.created': 'An AI app used a tool', 'mcp-tools.snapshot': 'The tools of the portal',
  'definition-requests.created': 'Asks every portal for its definition', 'definition.snapshot': 'The definition of the portal',
  'screen-texts.snapshot': 'The texts of the screens',
  'blocked-requests.created': 'Requests over a limit', 'traffic.snapshot': 'How many requests there were', 'pace.snapshot': 'How fast it answers and how often it fails',
  'screen-errors.created': 'A page broke', 'server-errors.created': 'The server failed at something',
};
/** Sent by every portal under one name: the only event without its sender's id in front. */
const SHARED_SENDS = { 'platform.snapshot.requested': 'A portal started and asks for what it missed' };

/** What the engine makes every portal hear (engine/src/events.rs `bindings`). */
export const ENGINE_HEARS = {
  'superadmin.#': 'Organizations, members and sign-ins',
  'admin.app-settings.*': 'The currency and formats of an organization',
  'admin.brand.snapshot': 'Logo and colours', 'admin.screen-formats.snapshot': 'How dates and numbers are written',
  'admin.role-readers.snapshot': 'Who may only read',
  'localization.languages.snapshot': 'Languages', 'localization.people.snapshot': 'Languages people chose',
  'localization.texts-*.snapshot': 'Translations of the portal', 'localization.text-requests.created': 'Asks for the texts to translate',
  'mcp.access.snapshot': 'Which AI apps may use what', 'mcp.tool-requests.created': 'Asks for the tools',
  'tech.portal-modes.snapshot': 'Portals that are closed for now', 'tech.traffic-rules.snapshot': 'Limits on requests',
  'uploads.sync-requests.created': 'Asks for the files', 'workflows.record-actions.created': 'A workflow changes a record',
  '*.definition-requests.created': 'Asks for the definition', '*.person-languages.updated': 'A person chose a language',
  '*.tours-seen.updated': 'A person took the first tour', '*.option-lists.updated': 'Only portals with lists of choices: a list with the same id changed',
};
/** Heard when `main.rs` says so: the function of `Extension`, and the events it brings. */
const SWITCHES = {
  customers: ['customers.sign-ins.created', 'customers.sign-ins.updated'],
  lookups: ['integrations.lookup-answers.created'],
  definitions: ['*.definition.snapshot'],
  ai_prompts: ['integrations.ai-answers.created', 'integrations.deliveries.created', 'integrations.deliveries.updated'],
};

/** Events sent from outside core/platform, so nothing here sends them. Mistakes of portals do not belong here. */
export const OUTSIDE = {
  'superadmin.#': 'The super-admin (core/portal/server/platform/events.ts) tells about organizations, members and sign-ins.',
  'superadmin.partners.requested': 'The super-admin (core/portal/server/platform/partners.ts) starts and asks who may sign in for a partner.',
};

/** Whether a routing key fits a binding (`*` is one word, `#` any number); a `*` in the key stands for some word. */
export function fits(binding, event) {
  const [b, e] = [binding.split('.'), event.split('.')];
  const like = (x, y) => x.includes('*') && new RegExp(`^${x.replaceAll('*', '.*')}$`).test(y);
  const word = (x, y) => x === y || like(x, y) || like(y, x);
  const from = (i, j) => (i === b.length ? j === e.length : b[i] === '#' ? from(i + 1, j) || (j < e.length && from(i, j + 1)) : j < e.length && word(b[i], e[j]) && from(i + 1, j + 1));
  return from(0, 0);
}

const text = (token) => (/^"/.test(token ?? '') ? token.slice(1, -1) : undefined);
const CONST = /(^|::)[A-Z][A-Z0-9_]+$/;
/** Calls that only look at a name, or take names of prompts. */
const LOOKS = /^(matches!|assert\w*!|warn!|error!|PromptDef::\w+|Some|check|expect)$|(^|_)(contains|with|prefix|suffix|once|eq)$|::new$/;

/** Small functions that send an event named with a parameter: their name, where the parameter is and what it makes. */
function helpers(source) {
  const all = [];
  for (const { words: w } of source.files.values()) w.forEach((word, i) => {
    if (word !== 'fn') return;
    const open = w.indexOf('(', i);
    const end = closing(w, open);
    const body = w.indexOf('{', end);
    if (body < 0 || w.slice(end, body).includes(';')) return;
    const names = split(w.slice(open + 1, end), ',').filter((p) => p.length && !p.includes('self')).map((p) => p.filter((x) => x !== 'mut')[0]);
    const inside = w.slice(body, closing(w, body));
    if (!inside.some((x) => /envelope|Envelope::new|^say$|^tell$/.test(x))) return;
    for (const said of inside.map(text).filter(Boolean)) {
      const at = names.findIndex((n) => said.includes(`{${n}}`));
      const made = said.replace(/^\{(portal|me)?\}\./, '~.').replace(/^\{(\w+)\}\.(created|updated|deleted|snapshot)$/, '~.{$1}.$2');
      if (at >= 0 && /^(~|[a-z-]+)(\.(\{\w+\}|[a-z-]+)){1,2}$/.test(made)) all.push({ name: w[i + 1], at, hole: `{${names[at]}}`, made });
    }
  });
  return all;
}

/** The events Rust sends by itself: `~` is the portal it runs in, `*` a word only known when it runs. */
export function sentIn(source) {
  const found = new Set();
  const add = (event) => {
    const [who, what, did, more] = event.replace(/\{\w*\}/g, '*').split('.');
    // The engine sends the records of a module, so `<id>.*.updated` says nothing new; `….system` is the name of a prompt.
    if (who !== '*' && !['system', 'user', undefined].includes(did) && !more && /^[a-z*-]+$/.test(what + did) && !(what === '*' && [...ACTIONS, '*'].includes(did))) found.add(`${who}.${what}.${did}`);
  };
  const small = helpers(source);
  for (const [file, { words: w }] of source.files) {
    const known = (name) => { try { return source.value(name, file); } catch { return undefined; } };
    const calls = [];
    for (let i = 0; i < w.length; i++) {
      if ('([{'.includes(w[i])) calls.push(w[i] === '(' && /^[\w:]+!?$/.test(w[i - 1]) ? w[i - 1] : '');
      else if (')]}'.includes(w[i])) calls.pop();
      if (w[i] === '(' && w[i - 2] !== 'fn') {
        for (const h of small.filter((x) => x.name === w[i - 1]?.split('::').at(-1))) {
          const arg = split(w.slice(i + 1, closing(w, i)), ',').filter((p) => p.length)[h.at] ?? [];
          for (const x of arg.map((t) => text(t) ?? (CONST.test(t) ? known(t) : undefined))) if (typeof x === 'string' && /^[a-z-]+(\.[a-z-]+)?$/.test(x)) add(h.made.replace(h.hole, x));
        }
      }
      let said = text(w[i]);
      let end = i;
      if (w[i] === 'format!') {
        end = closing(w, i + 1);
        said = text(w[i + 2])?.replace(/\{([A-Z]\w+)\}/g, (_, name) => known(name)).replace(/^\{(portal|me|id)?\}(?=\.)/, '~');
      } else if (CONST.test(w[i])) said = known(w[i]);
      if (typeof said !== 'string') continue;
      const [before, after, call] = [w[i - 1], w[end + 1], calls.at(-1) ?? ''];
      const told = ['(', ',', '&'].includes(before) && [',', ')'].includes(after) && call && (call === 'Envelope::new' || !LOOKS.test(call));
      const named = before === '=' && w[i - 2] === 'kind';
      const chosen = before === '>' && w[i - 2] === '=' || before === '=>' || (before === '{' && after === '}' && w[i] === 'format!');
      if (told || named || chosen) add(said);
      i = end;
    }
  }
  return found;
}

/** Those of one portal. */
const sentBy = (found, id) => [...found].filter((e) => e.startsWith('~.') || e.startsWith(`${id}.`)).map((e) => e.replace('~', id));

function hears(def, source, engine) {
  const list = [
    ...(def.reactions ?? []).map((r) => ({ on: r.on, does: `${r.action === 'create' ? 'makes' : 'updates'} ${def.modules.find((m) => m.id === r.module)?.name ?? r.module}` })),
    ...(def.subscribe ?? []).map((on) => ({ on, does: 'keeps it' })),
  ];
  if (!source) return list;
  const code = source.functionAt('main', 'bindings') ? source.value('bindings', 'main')() : [];
  for (const [name, events] of Object.entries(SWITCHES)) if (source.functionAt('main', name) && source.functionAt('main', name).words[0] !== 'false') code.push(...events);
  return [...list, ...[...new Set(code)].map((on) => ({ on, does: 'own code' }))];
}

/** Every portal and worker: `{ id, name, modules, special, hears }`, and problems found while reading. */
export function readPortals(root) {
  const read = (path) => JSON.parse(readFileSync(join(root, path), 'utf8'));
  const engine = crate(join(root, 'engine/src'));
  const engineSends = [...sentIn(engine)];
  const problems = [];
  const parts = read('catalog/apps.json').apps.map((app) => {
    const def = read(`portals/${app.id}/portal.json`);
    const source = crate(join(root, 'portals', app.id, 'server/src'), { portal_engine: engine });
    let heard = [];
    try { heard = hears(def, source); } catch (e) { problems.push(`${app.id}: cannot read fn bindings (${e.message}); keep it a plain list of names`); }
    const special = new Set([...sentBy(sentIn(source), app.id), ...sentBy(engineSends.filter((e) => e[0] !== '~'), app.id)]);
    for (const m of def.modules) for (const a of ACTIONS) special.delete(`${app.id}.${m.id}.${a}`);
    for (const e of Object.keys(ENGINE_SENDS)) special.delete(`${app.id}.${e}`);
    return { id: app.id, name: app.name, modules: def.modules, special: [...special].sort(), hears: heard };
  });
  for (const id of readdirSync(join(root, 'workers')).sort()) {
    const source = crate(join(root, 'workers', id, 'src'), { portal_engine: engine });
    const file = [...source.files.keys()].find((f) => source.has('HEARS', f));
    const heard = file ? [source.value('HEARS', file)].flat() : [];
    parts.push({ id, name: id, worker: true, modules: [], special: sentBy(sentIn(source), id).sort(), hears: heard.map((on) => ({ on, does: 'own code' })) });
  }
  const told = engineSends.filter((e) => e[0] === '~').map((e) => e.slice(2));
  for (const e of told) if (!Object.keys(ENGINE_SENDS).some((k) => fits(k, e))) problems.push(`engine: sends <portal>.${e}; name it in ENGINE_SENDS (scripts/lib/events.mjs)`);
  const words = new Set([...engine.files.values()].flatMap((f) => f.words).flatMap((t) => (text(t) ?? '').split('.')));
  for (const k of Object.keys(ENGINE_SENDS)) if (!words.has(k.split('.')[0])) problems.push(`engine: no longer sends <portal>.${k}; take it out of ENGINE_SENDS (scripts/lib/events.mjs)`);
  return { parts, problems };
}

/** All events there are, with who sends each and what it is. */
export function eventsOf(parts) {
  const all = Object.entries(SHARED_SENDS).map(([event, what]) => ({ event, what, by: '*' }));
  for (const p of parts) {
    for (const m of p.modules) for (const a of ACTIONS) all.push({ event: `${p.id}.${m.id}.${a}`, what: m.name, by: p.id });
    for (const event of p.special) all.push({ event, what: '', by: p.id });
    if (!p.worker) for (const [e, what] of Object.entries(ENGINE_SENDS)) all.push({ event: `${p.id}.${e}`, what, by: p.id });
  }
  return all;
}

/** Everything heard that nobody sends. */
export function checkEvents(parts, outside = OUTSIDE) {
  const events = eventsOf(parts).map((e) => e.event);
  const lost = (on) => !(on in outside) && !events.some((e) => fits(on, e));
  const problems = parts.flatMap((p) => [...new Set(p.hears.map((h) => h.on))].filter(lost).map((on) => `${p.id}: hears ${on}, which nobody sends`));
  for (const on of Object.keys(ENGINE_HEARS)) if (lost(on)) problems.push(`engine: hears ${on}, which nobody sends`);
  return problems;
}

const title = (id) => (id[0].toUpperCase() + id.slice(1)).replaceAll('-', ' ').replaceAll('*', '…').replace(/^(Ai|Dns|Otp)\b/, (w) => w.toUpperCase());
const table = (head, rows) => (rows.length ? [`| ${head.join(' | ')} |`, `|${' --- |'.repeat(head.length)}`, ...rows.map((r) => `| ${r.map((c) => c.replaceAll('|', '\\|')).join(' | ')} |`), ''] : []);

/** docs/events.md. */
export function eventsPage(parts) {
  const all = eventsOf(parts);
  const names = new Map(parts.map((p) => [p.id, p.name]));
  // Who hears every record of every portal is said once, at the top.
  const everything = (on) => /^[*#]/.test(on) && (on === '#' || on.startsWith('*.*'));
  const listeners = (match) => [...new Set(parts.filter((p) => p.hears.some((h) => !everything(h.on) && match(h.on))).map((p) => p.name))].join(', ');
  const code = (s) => `\`${s}\``;
  const out = [
    '# Events between portals', '',
    'Written by `node scripts/events.mjs` from every `portal.json` and the Rust of the portals, workers and engine. Do not edit it:',
    'change the portal, run the script again. `node scripts/check-portals.mjs` fails when this file is old, or when somebody hears an',
    'event nobody sends.', '',
    'An event is named `<portal>.<module>.<what happened>`, and only that portal may send it. Every module of a portal sends',
    `${ACTIONS.map(code).join(', ')} for its records; below, \`<portal>.<module>.*\` stands for these four. In what is heard, \`*\` is any one word and \`#\` any words.`, '',
    `Hear the records of every portal: ${parts.filter((p) => p.hears.some((h) => everything(h.on))).map((p) => p.name).sort().join(', ')}. They are left out of "Heard by".`, '',
    '## Every portal', '', 'The engine sends these for each portal, when they apply:', '',
    ...table(['Event', 'What', 'Heard by'], [
      ...Object.entries(ENGINE_SENDS).map(([e, what]) => [code(`<portal>.${e}`), what, listeners((on) => on.startsWith('*') && fits(on, `x.${e}`))]),
      ...Object.entries(SHARED_SENDS).map(([e, what]) => [code(e), what, listeners((on) => on === e)]),
    ]),
    'And each portal hears these through the engine, but not those it sends itself:', '',
    ...table(['Event', 'What'], Object.entries(ENGINE_HEARS).map(([e, what]) => [code(e), what])),
  ];
  for (const p of [...parts].sort((a, b) => a.name.localeCompare(b.name))) {
    out.push(`## ${p.worker ? `Worker ${p.name}` : p.name}`, '');
    out.push(...table(['Sends', 'What', 'Heard by'], [
      ...p.modules.map((m) => [code(`${p.id}.${m.id}.*`), m.name, listeners((on) => !on.startsWith('*') && ACTIONS.some((a) => fits(on, `${p.id}.${m.id}.${a}`)))]),
      ...p.special.map((e) => [code(e), title(e.split('.')[1]), listeners((on) => (!e.includes('*') || !on.startsWith('*')) && fits(on, e))]),
    ]));
    // One row for the events of one module that lead to the same: `x.y.created`, `.updated`.
    const heard = new Map();
    for (const h of p.hears) heard.set(h.on, new Set([...heard.get(h.on) ?? [], h.does]));
    const rows = new Map();
    for (const [on, does] of heard) {
      const [module, then] = [on.split('.').slice(0, 2).join('.'), [...does].join('; ')];
      const key = `${module} ${then}`;
      if (rows.has(key)) rows.get(key).more.push(code(on.slice(module.length)));
      else rows.set(key, { on, then, more: [] });
    }
    out.push(...table(['Hears', 'From', 'What', 'Then'], [...rows.values()].map(({ on, then, more }) => {
      const [who, module] = on.split('.');
      const what = new Set(all.filter((e) => !/^[*#]/.test(on) && fits(on, e.event)).map((e) => e.what || title(e.event.split('.')[1])));
      const from = who === 'platform' || /^[*#]/.test(who) ? 'Every portal' : who === 'superadmin' ? 'Super-admin' : names.get(who) ?? who;
      const said = ENGINE_SENDS[on.slice(2)] ?? ([...what].join(', ') || (everything(on) ? 'Every record' : title(module)));
      return [[code(on), ...more].join(', '), from, said, then];
    })));
  }
  return `${out.join('\n').trimEnd()}\n`;
}
