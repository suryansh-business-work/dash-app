/** The values a step can read, for the "Insert a value" menu, and the keys its rows can have. */
import type { Catalog, Config, Drawing, Step } from './api.ts';
import { before, nameOf, optionRows } from './graph.ts';

export type Offer = { group: string; label: string; ref: string };

type Row = { key?: string };
const keysOf = (value: unknown) => optionRows(value).map((r: Row) => r.key ?? '').filter(Boolean);

const RESULTS: Record<string, string[]> = {
  ai_decide: ['choice', 'confidence', 'reason'],
  http: ['body', 'status'],
  change_data: ['items', 'count'],
  change_record: ['record', 'after'],
  loop: ['items', 'count', 'failed'],
  send_message: ['status', 'to'],
  approval: ['choice', 'comment', 'by'],
  run_workflow: ['output', 'status'],
  switch: ['value'],
  condition: ['result'],
};

function resultsOf(step: Step): string[] {
  if (step.kind === 'agent') {
    const named = keysOf(step.config.shape);
    return named.length ? named.map((k) => `data.${k}`) : ['text'];
  }
  if (step.kind !== 'ai_write') return RESULTS[step.kind] ?? [];
  return step.config.format === 'json' ? keysOf(step.config.shape).map((k) => `data.${k}`) : ['text'];
}

/** The fields of an event (`crm.leads.created`): those of the known records, and those really seen. */
export function eventFields(catalog: Catalog, event: string): string[] {
  const [portal, module] = event.split('.');
  const known = catalog.known.find((k) => k.portal === portal && k.module === module)?.fields.map((f) => f.key) ?? [];
  const seen = catalog.seen.filter((s) => s.event === event).flatMap((s) => s.fields);
  return [...new Set([...known, ...seen])];
}

export function offersFor(d: Drawing, catalog: Catalog, id: string): Offer[] {
  const earlier = before(d, id).map((key) => d.nodes.find((n) => n.id === key)!);
  const fields = [...new Set(d.starts.events.flatMap((e) => eventFields(catalog, e.event)))];
  const all = (group: string, root: string, keys: string[]) => keys.map((k) => ({ group, label: k, ref: `${root}.${k}` }));
  const kept = earlier.filter((s) => s.kind === 'set_values').flatMap((s) => keysOf(s.config.values));
  return [
    ...all('Run inputs', 'input', d.inputs.map((i) => i.key)),
    ...(d.starts.events.length ? all('The event', 'event', ['id', 'title', 'actor', ...fields.map((f) => `values.${f}`)]) : []),
    ...all('Values set before', 'vars', [...new Set(kept)]),
    ...(earlier.some((s) => s.kind === 'loop') ? ['item', 'index'].map((ref) => ({ group: 'For each', label: ref, ref })) : []),
    ...earlier.flatMap((s) => all(nameOf(catalog, s), `steps.${s.id}`, resultsOf(s))),
    ...['today', 'now', 'run.url', 'run.startedBy', 'workflow.name'].map((ref) => ({ group: 'This run', label: ref, ref })),
  ];
}

/** Suggestions for the names in a step's rows: the fields of the record it writes, or the inputs of the workflow it runs. */
export function rowKeys(catalog: Catalog, step: Step): string[] {
  const of = (c: Config, key: string) => String(c[key] ?? '');
  if (step.kind === 'change_record') return eventFields(catalog, `${of(step.config, 'portal')}.${of(step.config, 'module')}`);
  if (step.kind === 'run_workflow') return catalog.workflows.find((w) => w.id === step.config.workflow)?.inputs?.map((i) => i.key) ?? [];
  return [];
}

/** Settings that mean nothing with the others as they are. */
export function hidden(kind: string, value: (key: string) => unknown): string[] {
  switch (kind) {
    case 'http': return value('method') === 'GET' ? ['body'] : [];
    case 'delay': return value('mode') === 'until' ? ['amount', 'unit'] : ['until'];
    case 'ai_write': return value('format') === 'json' ? [] : ['shape'];
    case 'send_message': return value('channel') === 'email' ? ['template'] : ['subject'];
    case 'change_record': return value('action') === 'create' ? ['record'] : [];
    case 'change_data': {
      const uses: Record<string, string[]> = { filter: ['match', 'rules'], sort: ['field', 'direction'], limit: ['limit'], unique: ['field'], pick: ['field'] };
      const own = uses[String(value('operation'))] ?? [];
      return ['field', 'match', 'rules', 'direction', 'limit'].filter((k) => !own.includes(k));
    }
    default: return [];
  }
}
