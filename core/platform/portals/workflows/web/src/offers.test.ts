import { describe, expect, it } from 'vitest';
import { catalog, drawing, step } from './fixtures.ts';
import { eventFields, hidden, offersFor, rowKeys } from './offers.ts';

describe('values a step can read', () => {
  const refs = (d = drawing(), id = 'mail') => offersFor(d, catalog, id).map((o) => o.ref);

  it('are the inputs, the results of earlier steps and the run itself', () => {
    expect(refs()).toEqual(['input.amount', 'steps.ask.choice', 'steps.ask.confidence', 'steps.ask.reason', 'today', 'now', 'run.url', 'run.startedBy', 'workflow.name']);
    expect(refs(drawing(), 'start')).not.toContain('steps.ask.choice');
  });

  it('are the event, values set before, loops and the fields AI was asked for', () => {
    const d = drawing({
      nodes: [
        step('start', 'start'), step('vars', 'set_values', { config: { values: [{ key: 'total' }, {}] } }), step('each', 'loop'),
        step('text', 'ai_write'), step('data', 'ai_write', { config: { format: 'json', shape: [{ key: 'city' }] } }),
        step('agent', 'agent'), step('sorter', 'agent', { config: { shape: [{ key: 'kind' }] } }), step('end', 'finish'),
      ],
      edges: ['start', 'vars', 'each', 'text', 'data', 'agent', 'sorter'].map((from, i, all) => ({ from, exit: 'next', to: all[i + 1] ?? 'end' })),
      starts: { byHand: 'nobody', events: [{ event: 'crm.leads.created', match: 'all', rules: [], once: false }] },
    });
    expect(refs(d, 'end')).toEqual(expect.arrayContaining(['event.id', 'event.values.budget', 'vars.total', 'item', 'steps.text.text', 'steps.data.data.city', 'steps.agent.text', 'steps.sorter.data.kind']));
  });

  it('know the fields of records and of events really seen', () => {
    expect(eventFields(catalog, 'crm.leads.created')).toEqual(['name', 'status', 'budget']);
    expect(eventFields(catalog, 'shop.orders.created')).toEqual(['total']);
  });
});

it('suggests the names of rows', () => {
  expect(rowKeys(catalog, step('a', 'change_record', { config: { portal: 'crm', module: 'leads' } }))).toEqual(['name', 'status']);
  expect(rowKeys(catalog, step('a', 'change_record'))).toEqual([]);
  expect(rowKeys(catalog, step('a', 'run_workflow', { config: { workflow: 'w1' } }))).toEqual(['amount']);
  expect(rowKeys(catalog, step('a', 'run_workflow', { config: { workflow: 'w2' } }))).toEqual([]);
  expect(rowKeys(catalog, step('a', 'merge'))).toEqual([]);
});

it('hides settings that mean nothing with the others', () => {
  const of = (kind: string, config: Record<string, unknown>) => hidden(kind, (k) => config[k]);
  expect([of('http', { method: 'GET' }), of('http', { method: 'POST' })]).toEqual([['body'], []]);
  expect([of('delay', { mode: 'until' }), of('delay', { mode: 'for' })]).toEqual([['amount', 'unit'], ['until']]);
  expect([of('ai_write', { format: 'json' }), of('ai_write', {})]).toEqual([[], ['shape']]);
  expect([of('send_message', { channel: 'email' }), of('send_message', { channel: 'sms' })]).toEqual([['template'], ['subject']]);
  expect([of('change_record', { action: 'create' }), of('change_record', { action: 'update' })]).toEqual([['record'], []]);
  expect(of('change_data', { operation: 'sort' })).toEqual(['match', 'rules', 'limit']);
  expect(of('change_data', { operation: 'count' })).toHaveLength(5);
  expect(of('merge', {})).toEqual([]);
});
