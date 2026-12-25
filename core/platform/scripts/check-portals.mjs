// Checks every portal definition (portals/<id>/portal.json) against the catalog and against each other.
// The Rust engine repeats the per-portal checks at startup; this script adds the cross-portal ones (reactions, events
// nobody sends) and that docs/events.md and docs/icons.html are up to date.
//   node scripts/check-portals.mjs            exit 1 on any problem
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { events } from './events.mjs';
import { icons } from './icons.mjs';
import { checkCapabilities } from './lib/capabilities.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
const catalog = JSON.parse(readFileSync(join(root, 'catalog/apps.json'), 'utf8'));
const problems = [];
const fail = (where, message) => problems.push(`${where}: ${message}`);

export const FIELD_TYPES = ['text', 'longtext', 'email', 'phone', 'url', 'number', 'currency', 'date', 'datetime', 'select', 'multiselect', 'tags', 'boolean', 'ref', 'file'];
// Types a file field may accept (the engine's files::KNOWN_TYPES and VIDEO_TYPES); `image/*` style wildcards match their group.
export const FILE_TYPES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp', 'application/pdf',
  'application/vnd.openxmlformats-officedocument.wordprocessingml.document', 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
  'application/vnd.openxmlformats-officedocument.presentationml.presentation', 'application/msword', 'application/vnd.ms-excel',
  'application/vnd.ms-powerpoint', 'text/csv', 'text/plain', 'video/mp4', 'video/webm', 'video/quicktime'];
const MAX_SIZE_MB = 25;
const mimeMatches = (accept, mime) => (accept.endsWith('/*') ? mime.startsWith(accept.slice(0, -1)) : accept === mime);
const RESERVED = new Set(['id', 'orgId', 'createdAt', 'updatedAt', 'createdBy', 'updatedBy', 'version', 'deletedAt', 'values', 'source']);
const SLUG = /^[a-z][a-z0-9-]{1,30}$/;
const KEY = /^[a-z][a-zA-Z0-9]{0,30}$/;
const OPTION = /^[a-z0-9][a-z0-9-]{0,40}$/;
const ACTIONS = ['created', 'updated', 'deleted'];
const SECTION_KINDS = ['overview', 'module', 'members', 'events', 'activity', 'lists', 'custom'];
const NUMERIC = ['number', 'currency'];
const CHOICE = ['select', 'multiselect'];
// The engine's def::MAX_MODULES and def::MAX_FIELDS.
const MAX_MODULES = 32;
const MAX_FIELDS = 40;

function checkValue(where, field, value) {
  if (value === null) return;
  const t = field.type;
  if (t === 'boolean') { if (typeof value !== 'boolean') fail(where, `${field.key} needs true or false`); return; }
  if (NUMERIC.includes(t)) { if (typeof value !== 'number') fail(where, `${field.key} needs a number`); return; }
  if (t === 'ref' || t === 'file') return fail(where, `${field.key}: ref and file fields take ids, not fixed values`);
  if (t === 'multiselect' || t === 'tags') {
    if (!Array.isArray(value)) return fail(where, `${field.key} needs a list`);
    if (t === 'multiselect') for (const v of value) if (!field.options.some((o) => o.value === v)) fail(where, `${field.key}: "${v}" is not an option`);
    return;
  }
  if (typeof value !== 'string') return fail(where, `${field.key} needs text`);
  if (t === 'select' && !field.options.some((o) => o.value === value)) fail(where, `${field.key}: "${value}" is not an option (${field.options.map((o) => o.value).join(', ')})`);
}

function checkFilters(where, module, filters = []) {
  for (const f of filters) {
    const field = module.fields.find((x) => x.key === f.field);
    if (!field) { fail(where, `filter field "${f.field}" is not in ${module.id}`); continue; }
    if (!['eq', 'ne', 'in', 'nin', 'lte', 'gte'].includes(f.op)) fail(where, `filter op "${f.op}"`);
    if (f.value === '$today') { if (!['date'].includes(field.type)) fail(where, `$today needs a date field (${f.field})`); continue; }
    const values = ['in', 'nin'].includes(f.op) ? f.value : [f.value];
    if (!Array.isArray(values)) { fail(where, `${f.op} needs a list`); continue; }
    for (const v of values) checkValue(`${where} filter`, { ...field, type: field.type === 'multiselect' ? 'select' : field.type }, v);
  }
}

// ref: `module` names a module of this portal (not required when it is the field's own); file: `accept`,
// `maxSizeMb` (1–25) and `multiple`. Neither is searched or has a default; files are no filters.
function checkLinkField(portal, module, field, fw) {
  const isRef = field.type === 'ref';
  const isFile = field.type === 'file';
  if ((field.module !== undefined) !== isRef) fail(fw, 'module goes with ref fields (and they need one)');
  if (field.maxLength !== undefined && (field.type !== 'longtext' || !Number.isInteger(field.maxLength) || field.maxLength < 1 || field.maxLength > 200_000)) fail(fw, 'maxLength goes with longtext fields and is 1 to 200000');
  if (!isFile && (field.accept !== undefined || field.maxSizeMb !== undefined || field.multiple !== undefined)) fail(fw, 'accept, maxSizeMb and multiple go with file fields');
  if (!isRef && !isFile) return;
  if (field.search) fail(fw, 'ref and file fields cannot be searched');
  if (field.defaultValue !== undefined) fail(fw, 'ref and file fields have no defaultValue');
  if (isRef && field.module !== undefined) {
    if (!(portal.modules ?? []).some((m) => m.id === field.module)) fail(fw, `module ${field.module} is not a module of ${portal.id}`);
    else if (field.module === module.id && field.required) fail(fw, 'a link to its own module cannot be required');
  }
  if (isFile) {
    if (field.filter) fail(fw, 'file fields cannot be filters');
    if (field.maxSizeMb !== undefined && !(Number.isInteger(field.maxSizeMb) && field.maxSizeMb >= 1 && field.maxSizeMb <= MAX_SIZE_MB)) fail(fw, `maxSizeMb must be a whole number from 1 to ${MAX_SIZE_MB}`);
    if (field.multiple !== undefined && typeof field.multiple !== 'boolean') fail(fw, 'multiple must be true or false');
    if (field.accept !== undefined) {
      if (!Array.isArray(field.accept) || field.accept.length === 0) fail(fw, 'accept needs a list of file types');
      else for (const a of field.accept) if (typeof a !== 'string' || !FILE_TYPES.some((t) => mimeMatches(a, t))) fail(fw, `accept ${a} is not a supported file type`);
    }
  }
}

function checkModule(portal, module) {
  const where = `${portal.id}/${module.id}`;
  if (!SLUG.test(module.id)) fail(where, 'module id must be lowercase-kebab');
  for (const k of ['name', 'singular', 'description', 'titleField']) if (typeof module[k] !== 'string' || !module[k]) fail(where, `${k} is required`);
  if (!Array.isArray(module.fields) || module.fields.length < 2 || module.fields.length > MAX_FIELDS) fail(where, `use 2 to ${MAX_FIELDS} fields`);
  const keys = new Set();
  for (const field of module.fields ?? []) {
    const fw = `${where}.${field.key}`;
    if (!KEY.test(field.key ?? '') || RESERVED.has(field.key)) fail(fw, 'field key must be camelCase and not reserved');
    if (keys.has(field.key)) fail(fw, 'duplicate field key');
    keys.add(field.key);
    if (!FIELD_TYPES.includes(field.type)) fail(fw, `unknown type "${field.type}"`);
    if (!field.label) fail(fw, 'label is required');
    if (CHOICE.includes(field.type)) {
      if (field.optionList !== undefined && !(portal.optionLists ?? []).some((l) => l.id === field.optionList)) fail(fw, `option list ${field.optionList} is not in optionLists`);
      if (!Array.isArray(field.options) || field.options.length < 2) fail(fw, 'choice fields need at least 2 options');
      const seen = new Set();
      for (const o of field.options ?? []) {
        if (!OPTION.test(o.value ?? '') || !o.label) fail(fw, `bad option ${JSON.stringify(o)}`);
        if (seen.has(o.value)) fail(fw, `duplicate option ${o.value}`);
        seen.add(o.value);
      }
    } else if (field.options || field.optionList) fail(fw, 'only select and multiselect have options');
    if (field.type === 'currency' && !/^[A-Z]{3}$/.test(field.currency ?? '')) fail(fw, 'currency fields need an ISO code');
    if (field.filter && !['select', 'multiselect', 'boolean', 'ref'].includes(field.type)) fail(fw, 'only select, multiselect, boolean and ref fields can be filters');
    if (field.search && !['text', 'longtext', 'email', 'phone', 'url'].includes(field.type)) fail(fw, 'only text-like fields can be searched');
    if (field.pattern) { try { new RegExp(field.pattern); } catch { fail(fw, 'pattern is not a valid regular expression'); } }
    if (field.defaultValue !== undefined) checkValue(fw, field, field.defaultValue);
    if (field.private !== undefined && typeof field.private !== 'boolean') fail(fw, 'private must be true or false');
    if (field.private && (field.filter || field.key === module.titleField)) fail(fw, 'a private field cannot be a filter or the title');
    checkLinkField(portal, module, field, fw);
    for (const k of Object.keys(field)) if (!['key', 'label', 'type', 'help', 'required', 'options', 'optionList', 'pattern', 'patternMessage', 'defaultValue', 'list', 'search', 'filter', 'currency', 'module', 'accept', 'maxSizeMb', 'maxLength', 'multiple', 'private', 'addNew', 'fromCrm'].includes(k)) fail(fw, `unknown property ${k}`);
  }
  const title = module.fields?.find((f) => f.key === module.titleField);
  if (!title || !['text', 'email'].includes(title.type) || !title.required) fail(where, 'titleField must be a required text field');
  if (module.boardField && module.fields?.find((f) => f.key === module.boardField)?.type !== 'select') fail(where, 'boardField must be a select field');
  const sort = module.defaultSort ?? {};
  if (!['asc', 'desc'].includes(sort.dir) || !(keys.has(sort.field) || ['createdAt', 'updatedAt'].includes(sort.field))) fail(where, 'defaultSort needs a known field and asc or desc');
  for (const set of module.unique ?? []) for (const k of set) {
    if (!keys.has(k)) fail(where, `unique field ${k} is unknown`);
    else if (module.fields.find((f) => f.key === k).type === 'file') fail(where, `file field ${k} cannot be unique`);
  }
  if (!module.fields?.some((f) => f.list)) fail(where, 'mark at least one field as list (table column)');
  if (module.owner !== undefined) {
    const owner = module.fields?.find((f) => f.key === module.owner);
    if (!owner || owner.type !== 'email' || !owner.required) fail(where, 'owner must be a required email field');
  }
  if (module.writes !== undefined && !['api', 'extension'].includes(module.writes)) fail(where, 'writes must be "api" or "extension"');
  if (module.ownFields !== undefined && typeof module.ownFields !== 'boolean') fail(where, 'ownFields must be true or false');
  for (const k of Object.keys(module)) if (!['id', 'name', 'singular', 'description', 'titleField', 'boardField', 'unique', 'defaultSort', 'fields', 'owner', 'writes', 'ownFields'].includes(k)) fail(where, `unknown property ${k}`);
}

/** Gives every field with an `optionList` that list's options after its own, as the engine does. */
export function fillOptions(portal) {
  for (const m of portal.modules ?? []) for (const f of m.fields ?? []) {
    const list = f.optionList && (portal.optionLists ?? []).find((l) => l.id === f.optionList);
    if (list) f.options = [...(f.options ?? []), ...(list.options ?? [])];
  }
}

// Choices an organization may make its own: portals with the same list id share what it made of them, by events.
function checkLists(portal) {
  const where = portal.id;
  const lists = portal.optionLists ?? [];
  const seen = new Set();
  for (const l of lists) {
    const lw = `${where} list ${l.id}`;
    if (!SLUG.test(l.id ?? '') || seen.has(l.id)) fail(lw, 'use a kebab id of its own');
    seen.add(l.id);
    if (!l.name || !l.description) fail(lw, 'name and description are required');
    if (!Array.isArray(l.options) || l.options.length < 2) fail(lw, 'use at least 2 options');
    for (const o of l.options ?? []) if (Object.keys(o).some((k) => !['value', 'label'].includes(k))) fail(lw, `bad option ${JSON.stringify(o)}`);
    if (!portal.modules.some((m) => m.fields.some((f) => f.optionList === l.id))) fail(lw, 'no field uses it');
    for (const k of Object.keys(l)) if (!['id', 'name', 'description', 'options'].includes(k)) fail(lw, `unknown property ${k}`);
  }
  if ((portal.sections ?? []).some((s) => s.kind === 'lists') !== lists.length > 0) fail(where, 'a lists section goes with optionLists');
}

export function checkPortal(portal, app) {
  const where = portal.id ?? '?';
  if (portal.id !== app.id) fail(where, `id must be "${app.id}"`);
  if (portal.name !== app.name) fail(where, `name must be "${app.name}" (catalog)`);
  if (!portal.description) fail(where, 'description is required');
  if (!Array.isArray(portal.modules) || portal.modules.length < 1 || portal.modules.length > MAX_MODULES) fail(where, `use 1 to ${MAX_MODULES} modules`);
  const ids = new Set();
  for (const m of portal.modules ?? []) {
    if (ids.has(m.id)) fail(where, `duplicate module ${m.id}`);
    ids.add(m.id);
    checkModule(portal, m);
  }
  checkLists(portal);
  const moduleOf = (id) => portal.modules.find((m) => m.id === id);
  for (const k of portal.kpis ?? []) {
    const kw = `${where} kpi ${k.id}`;
    const m = moduleOf(k.module);
    if (!m) { fail(kw, `module ${k.module} is unknown`); continue; }
    if (!['count', 'sum', 'ratio'].includes(k.kind)) fail(kw, 'kind must be count, sum or ratio');
    if (!['number', 'currency', 'percent'].includes(k.format)) fail(kw, 'format must be number, currency or percent');
    if (k.kind === 'sum' && !NUMERIC.includes(m.fields.find((f) => f.key === k.field)?.type)) fail(kw, 'sum needs a number or currency field');
    if (k.kind === 'ratio' && (!k.of || k.format !== 'percent')) fail(kw, 'ratio needs "of" and format percent');
    if (!k.hint) fail(kw, 'hint is required');
    checkFilters(kw, m, k.where);
    checkFilters(kw, m, k.of);
  }
  if (!(portal.kpis ?? []).some((k) => k.featured)) fail(where, 'feature at least one KPI');
  for (const w of portal.widgets ?? []) {
    const ww = `${where} widget ${w.id}`;
    const m = moduleOf(w.module);
    if (!m) { fail(ww, `module ${w.module} is unknown`); continue; }
    const field = m.fields.find((f) => f.key === w.field);
    if (w.kind === 'group' && !['select', 'multiselect', 'tags', 'boolean', 'ref'].includes(field?.type)) fail(ww, 'group needs a select, multiselect, tags, boolean or ref field');
    if (w.kind === 'trend' && !(w.field === 'createdAt' || ['date', 'datetime'].includes(field?.type))) fail(ww, 'trend needs createdAt or a date field');
    if (w.sumField && !NUMERIC.includes(m.fields.find((f) => f.key === w.sumField)?.type)) fail(ww, 'sumField must be numeric');
    if (!['bar', 'line', 'doughnut'].includes(w.chart)) fail(ww, 'chart must be bar, line or doughnut');
    if (!w.description) fail(ww, 'description is required');
  }
  const sections = portal.sections ?? [];
  if (sections[0]?.kind !== 'overview') fail(where, 'the first section must be the overview');
  for (const s of sections) {
    if (!SECTION_KINDS.includes(s.kind)) fail(where, `section kind ${s.kind}`);
    if (s.kind === 'module' && !moduleOf(s.module)) fail(where, `section ${s.id} points at unknown module`);
    if (s.kind === 'custom' && s.module !== undefined && !moduleOf(s.module)) fail(where, `section ${s.id} points at unknown module`);
    if (!['module', 'custom'].includes(s.kind) && s.module !== undefined) fail(where, `section ${s.id}: only module and custom sections name a module`);
    if (s.group !== undefined && (typeof s.group !== 'string' || !s.group.trim())) fail(where, `section ${s.id}: group must be a label`);
    if (s.admin !== undefined && typeof s.admin !== 'boolean') fail(where, `section ${s.id}: admin must be true or false`);
    if (s.paths !== undefined && (s.kind !== 'custom' || !Array.isArray(s.paths) || s.paths.some((p) => !/^(POST )?[a-z][\w{}/-]*$/.test(p)))) fail(where, `section ${s.id}: paths are the routes of a custom page, without /o/{org}/`);
    if (s.waiting !== undefined && !portal.kpis?.some((k) => k.id === s.waiting && k.kind === 'count' && k.module === s.module)) fail(where, `section ${s.id}: waiting is a count KPI of its module`);
    for (const k of Object.keys(s)) if (!['id', 'label', 'kind', 'module', 'group', 'admin', 'paths', 'waiting'].includes(k)) fail(where, `section ${s.id}: unknown property ${k}`);
    if (!SLUG.test(s.id ?? '') || !s.label) fail(where, `section ${s.id} needs a kebab id and a label`);
  }
  for (const m of portal.modules ?? []) if (!sections.some((s) => ['module', 'custom'].includes(s.kind) && s.module === m.id)) fail(where, `module ${m.id} has no section`);
  if (sections.some((s) => s.kind === 'events') !== (portal.store === 'audit')) fail(where, 'an events section goes with store "audit"');
  if (sections.some((s) => s.kind === 'activity') !== (portal.store === 'stats')) fail(where, 'an activity section goes with store "stats"');
  if (sections.some((s) => s.kind === 'members') && portal.id !== 'admin') fail(where, 'only the admin portal has a members section');
  for (const k of Object.keys(portal)) if (!['id', 'name', 'description', 'modules', 'optionLists', 'kpis', 'widgets', 'sections', 'subscribe', 'store', 'reactions', 'tours', 'roleManagers'].includes(k)) fail(where, `unknown property ${k}`);
  for (const [i, tour] of (portal.tours ?? []).entries()) {
    const tw = `${where} tour ${tour.id ?? i + 1}`;
    if (!SLUG.test(tour.id ?? '') || tour.id === 'start' || portal.tours.findIndex((o) => o.id === tour.id) !== i) fail(tw, 'needs a kebab id of its own (not "start")');
    if (!tour.title || !tour.steps?.length) fail(tw, 'needs a title and steps');
    for (const step of tour.steps ?? []) {
      if (!step.title || !step.text) fail(tw, 'every step needs a title and a text');
      if (step.section !== undefined && !sections.some((s) => s.id === step.section)) fail(tw, `unknown section ${step.section}`);
    }
  }
}

// Events that are no record of a module, because their text is kept nowhere, with the values they carry.
const text = (key) => ({ key, type: 'text' });
const choice = (key, ...values) => ({ key, type: 'select', options: values.map((value) => ({ value })) });
const SENT = {
  'ai.meeting-deliveries': { fields: [...['recipient', 'subject', 'body', 'template', 'templateLanguage'].map(text), choice('channel', 'email', 'whatsapp'), choice('status', 'queued')] },
};

function sourceModule(portals, on) {
  const [pid, mid, action] = String(on).split('.');
  const portal = portals.get(pid);
  return { module: portal?.modules.find((m) => m.id === mid) ?? SENT[`${pid}.${mid}`], action, pid, mid };
}

export function checkReactions(portals) {
  for (const portal of portals.values()) {
    for (const [i, r] of (portal.reactions ?? []).entries()) {
      const where = `${portal.id} reaction ${i + 1} (${r.on})`;
      const { module: src, action, pid } = sourceModule(portals, r.on);
      if (!src || !ACTIONS.includes(action)) { fail(where, 'on must be <portal>.<module>.<created|updated|deleted> of an existing module'); continue; }
      if (pid === portal.id) fail(where, 'a portal does not react to its own events');
      const target = portal.modules.find((m) => m.id === r.module);
      if (!target) { fail(where, `target module ${r.module} is unknown`); continue; }
      if (!['create', 'update'].includes(r.action)) fail(where, 'action must be create or update');
      for (const c of r.when ?? []) {
        const f = src.fields.find((x) => x.key === c.field);
        if (!f) { fail(where, `when field ${c.field} is not in ${r.on}`); continue; }
        if (!['eq', 'ne', 'in', 'changed'].includes(c.op)) fail(where, `when op ${c.op}`);
        if (c.op !== 'changed') for (const v of c.op === 'in' ? c.value : [c.value]) checkValue(`${where} when`, f, v);
      }
      for (const [key, value] of Object.entries(r.set ?? {})) {
        const field = target.fields.find((f) => f.key === key);
        if (!field) { fail(where, `set field ${key} is not in ${portal.id}/${r.module}`); continue; }
        // Another portal's ids never name this portal's records or files.
        if (field.type === 'ref' || field.type === 'file') { fail(where, `cannot set the ref or file field ${key}`); continue; }
        if (typeof value === 'string' && value.startsWith('$')) {
          if (['$title', '$actor', '$id'].includes(value)) continue;
          const file = /^\$file\.([a-zA-Z0-9]+)$/.exec(value);
          if (file) {
            if (src.fields.find((f) => f.key === file[1])?.type !== 'file') fail(where, `${value} is not a file field of ${r.on}`);
            else if (field.type !== 'url') fail(where, `${key} takes ${value}, so it must be a url field`);
            continue;
          }
          const m = /^\$values\.([a-zA-Z0-9]+)$/.exec(value);
          const from = m && src.fields.find((f) => f.key === m[1]);
          if (!from) { fail(where, `${value} is not a field of ${r.on}`); continue; }
          if (field.type === 'select') {
            // A `when` on the same field (eq / in) limits which of its values can arrive.
            const allowed = (r.when ?? []).filter((c) => c.field === from.key && (c.op === 'eq' || c.op === 'in')).map((c) => (c.op === 'in' ? c.value : [c.value]));
            const reach = (from.options ?? []).filter((o) => allowed.every((vals) => vals.includes(o.value)));
            const missing = reach.filter((o) => !field.options.some((t) => t.value === o.value));
            if (from.type !== 'select' || missing.length) fail(where, `${key} copies ${value}, but its options differ (${missing.map((o) => o.value).join(', ') || from.type})`);
          }
        } else checkValue(where, field, value);
      }
      if (r.action === 'create') {
        for (const f of target.fields.filter((x) => x.required && x.defaultValue === undefined)) if (!(f.key in (r.set ?? {}))) fail(where, `create must set required field ${f.key}`);
      }
    }
  }
}

const portals = new Map();
for (const app of catalog.apps) {
  const file = join(root, 'portals', app.id, 'portal.json');
  if (!existsSync(file)) { fail(app.id, 'portal.json is missing'); continue; }
  let portal;
  try { portal = JSON.parse(readFileSync(file, 'utf8')); } catch (e) { fail(app.id, `invalid JSON: ${e.message}`); continue; }
  fillOptions(portal);
  portals.set(app.id, portal);
  checkPortal(portal, app);
}
checkReactions(portals);
problems.push(...checkCapabilities(JSON.parse(readFileSync(join(root, 'catalog/capabilities.json'), 'utf8')), portals));
if (!problems.length) problems.push(...events(true), ...icons(true));
if (problems.length) {
  console.error(problems.map((p) => `- ${p}`).join('\n'));
  console.error(`\n${problems.length} problem${problems.length === 1 ? '' : 's'} in ${portals.size} portal definitions.`);
  process.exit(1);
}
console.log(`All ${portals.size} portal definitions are valid.`);
