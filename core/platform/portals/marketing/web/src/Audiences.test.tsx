import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { useState } from 'react';
import type { Group } from './api.ts';
import { Audiences, GroupsEditor } from './Audiences.tsx';
import { groupsProblem, ruleProblem } from './filters.ts';
import { API, definition, member } from './fixtures.ts';

const rules = JSON.stringify([{ match: 'all', rules: [{ field: 'city', op: 'contains', value: 'pune' }] }]);
const pune = record({ name: 'Pune contacts', kind: 'segment', mode: 'live', match: 'all', rules, owner: 'sam@acme.com', memberCount: 12 }, { id: 'a1' });
const asha = record({ name: 'Asha', email: 'asha@example.com', city: 'Pune', stage: 'new' }, { id: 'c1' });
const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const counts = { total: 1, withEmail: 1, withPhone: 0, uniqueEmails: 1, optedOut: 0 };

describe('audience filters', () => {
  it('says what a filter still needs, as the server does', () => {
    expect(ruleProblem({ field: 'shoe', op: 'in' })).toBe('Pick a filter');
    expect(ruleProblem({ field: 'city', op: 'in' })).toBe('Pick how to compare it');
    expect(ruleProblem({ field: 'city', op: 'contains', value: ' ' })).toBe('Type what to look for');
    expect(ruleProblem({ field: 'score', op: 'between', values: ['9', '3'] })).toBe('Enter both numbers, smallest first');
    expect(ruleProblem({ field: 'createdAt', op: 'between', values: ['2026-01-01', '2026-02-01'] })).toBeNull();
    expect(ruleProblem({ field: 'lastActivity', op: 'last_days', value: '0' })).toBe('Enter a whole number of days from 1 to 3650');
    expect(groupsProblem([{ match: 'all', rules: [{ field: 'stage', op: 'in', values: [] }] }])).toBe('Group 1, filter 1: Pick at least one value');
  });
});

describe('Audiences', () => {
  it('says when there are no lists', async () => {
    mockApi({ [`GET ${API}/m/audiences`]: page([]) });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    expect(await screen.findByText('No audience lists yet. Create one to get started.')).toBeInTheDocument();
  });

  it('shows an error with a retry', async () => {
    mockApi({ [`GET ${API}/m/audiences`]: { status: 500, body: { error: 'Lists are not available' } } });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    expect(await screen.findByText('Lists are not available')).toBeInTheDocument();
  });

  it('lists the lists with their criteria', async () => {
    mockApi({ [`GET ${API}/m/audiences`]: page([pune]) });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    expect(await screen.findByText('Pune contacts')).toBeInTheDocument();
    expect(screen.getByText('1 filter')).toBeInTheDocument();
    expect(screen.getByText('Live')).toBeInTheDocument();
  });

  it('checks the filters, previews and creates a list', async () => {
    const api = mockApi({
      [`GET ${API}/m/audiences`]: page([]),
      [`POST ${API}/audiences/preview`]: { counts, sample: [asha] },
      [`POST ${API}/m/audiences`]: pune,
      [`POST ${API}/audiences/a1/refresh`]: { list: pune },
      [`GET ${API}/audiences/a1/members`]: { items: [asha], total: 1, page: 1, pageSize: 25, counts, list: pune },
    });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'New list' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add group' }));
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(await screen.findByText('Group 1, filter 1: Type what to look for')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Group 1 filter 1 value'), 'pune');
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    expect(await screen.findByText(/1 person matches now/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await userEvent.click(screen.getByRole('button', { name: 'Create list' }));
    expect(await screen.findByText('Give the list a name')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('List name'), 'Pune contacts');
    await userEvent.click(screen.getByLabelText(/^Fixed/));
    await userEvent.click(screen.getByRole('button', { name: 'Create list' }));
    expect(await screen.findByText('1 person right now')).toBeInTheDocument();
    const made = api.to(`POST ${API}/m/audiences`)[0]?.body as { values: Record<string, unknown> };
    expect(made.values).toMatchObject({ name: 'Pune contacts', kind: 'segment', mode: 'fixed', owner: 'sam@acme.com' });
    expect(JSON.parse(made.values.rules as string)).toEqual([{ match: 'all', rules: [{ field: 'city', op: 'contains', value: 'pune' }] }]);
  });

  it('adds and removes people on a live list', async () => {
    const bob = record({ name: 'Bob', email: 'bob@example.com' }, { id: 'c2' });
    const api = mockApi({
      [`GET ${API}/m/audiences`]: page([pune]),
      [`GET ${API}/audiences/a1/members`]: { items: [asha], total: 1, page: 1, pageSize: 25, counts, list: pune },
      [`GET ${API}/audiences/a1/candidates`]: { items: [bob], total: 1, page: 1, pageSize: 25 },
      [`POST ${API}/audiences/a1/members`]: { list: pune },
    });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Pune contacts'));
    await userEvent.click(await screen.findByRole('button', { name: 'Add people' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await within(dialog).findByText('Select at least one person to add')).toBeInTheDocument();
    await userEvent.click(await within(dialog).findByLabelText('Bob · bob@example.com'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add 1' }));
    await screen.findByText('1 person right now');
    await userEvent.click(screen.getByRole('button', { name: 'Remove' }));
    const confirm = screen.getByRole('dialog');
    expect(within(confirm).getByText('Remove this person from the list?')).toBeInTheDocument();
    await userEvent.click(within(confirm).getByRole('button', { name: 'Remove' }));
    const calls = api.to(`POST ${API}/audiences/a1/members`);
    expect(calls[0]?.body).toMatchObject({ add: ['c2'] });
    expect(calls[1]?.body).toMatchObject({ remove: ['c1'] });
  });

  it('removes or moves many people at once', async () => {
    const people = Array.from({ length: 12 }, (_, i) => record({ name: `P${i}` }, { id: `c${i}` }));
    const lists = [pune, record({ name: 'VIPs', mode: 'live', owner: 'amy@acme.com' }, { id: 'a2' }), record({ name: 'Old', mode: 'fixed' }, { id: 'a3' })];
    const api = mockApi({
      [`GET ${API}/m/audiences`]: page(lists), [`GET ${API}/audiences/a1/members`]: { items: people, total: 12, page: 1, pageSize: 25, counts, list: pune },
      [`POST ${API}/audiences/a1/members`]: { list: pune }, [`POST ${API}/audiences/a2/members`]: { status: 500, body: { error: 'Not now' } },
    });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await screen.findByText('VIPs');
    await choose('Owner', 'amy@acme.com');
    expect(screen.queryByText('Pune contacts')).toBeNull();
    await choose('Owner', 'Everyone');
    await userEvent.click(screen.getByText('Pune contacts'));
    const all = () => screen.findByRole('checkbox', { name: 'Tick everyone on this page' });
    await userEvent.click(await all());
    await userEvent.click(await all());
    expect(screen.queryByText(/ticked$/)).toBeNull();
    await userEvent.click(await all());
    await userEvent.click(screen.getByRole('button', { name: 'Remove them' }));
    const sure = screen.getByRole('dialog', { name: 'Remove 12 people from the list?' });
    expect(sure).toHaveTextContent('P9 and 2 more');
    await userEvent.click(within(sure).getByRole('button', { name: 'Remove' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect((api.to(`POST ${API}/audiences/a1/members`)[0]!.body as { remove: string[] }).remove).toHaveLength(12);

    await userEvent.click(screen.getByRole('checkbox', { name: 'Tick P0' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Tick P1' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Tick P0' }));
    expect(screen.getByText('1 person ticked')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Put in another list' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const put = async () => userEvent.click(screen.getByRole('button', { name: 'Put them there' }));
    await userEvent.click(screen.getByRole('button', { name: 'Put in another list' }));
    await put();
    expect(await screen.findByText('Pick the list they go to')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('List'));
    expect((await screen.findAllByRole('option')).map((o) => o.textContent)).toEqual(['VIPs']);
    await userEvent.click(screen.getByRole('option', { name: 'VIPs' }));
    await put();
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    expect(api.to(`POST ${API}/audiences/a1/members`)).toHaveLength(1);
    api.set(`POST ${API}/audiences/a2/members`, { list: lists[1] });
    await put();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`POST ${API}/audiences/a2/members`).at(-1)?.body).toMatchObject({ add: ['c1'] });
    expect(api.to(`POST ${API}/audiences/a1/members`)[1]?.body).toMatchObject({ remove: ['c1'] });

    await userEvent.click(screen.getByRole('checkbox', { name: 'Tick P2' }));
    await userEvent.click(screen.getByRole('button', { name: 'Untick' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Tick P2' }));
    await userEvent.click(screen.getByRole('button', { name: 'Put in another list' }));
    await choose('List', 'VIPs');
    await userEvent.click(screen.getByLabelText('Keep them in this list too'));
    await put();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`POST ${API}/audiences/a1/members`)).toHaveLength(2);
  }, 30_000);

  it('says when the other lists cannot load', async () => {
    const api = mockApi({ [`GET ${API}/m/audiences`]: page([pune]), [`GET ${API}/audiences/a1/members`]: { items: [asha], total: 1, page: 1, pageSize: 25, counts, list: pune } });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Pune contacts'));
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Tick Asha' }));
    api.set(`GET ${API}/m/audiences`, { status: 500, body: { error: 'Lists are away' } });
    await userEvent.click(screen.getByRole('button', { name: 'Put in another list' }));
    expect(await screen.findByText('Lists are away')).toBeInTheDocument();
  });

  it('keeps a fixed list as it is', async () => {
    const fixed = record({ ...pune.values, mode: 'fixed', syncedAt: '2026-12-01T10:00:00Z' }, { id: 'a1' });
    mockApi({ [`GET ${API}/m/audiences`]: page([fixed]), [`GET ${API}/audiences/a1/members`]: { items: [asha], total: 1, page: 1, pageSize: 25, counts, list: fixed } });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Pune contacts'));
    expect(await screen.findByText(/^Fixed on/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add people' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Remove' })).not.toBeInTheDocument();
  });
});

function Harness({ start }: Readonly<{ start: Group[] }>) {
  const [groups, setGroups] = useState(start);
  return <><GroupsEditor groups={groups} onChange={setGroups} /><output aria-label="groups">{JSON.stringify(groups)}</output></>;
}
const shown = () => JSON.parse(screen.getByLabelText('groups').textContent ?? '[]') as Group[];
const choose = async (label: string, option: string | RegExp) => {
  await userEvent.click(screen.getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

describe('GroupsEditor', () => {
  it('edits fields, comparisons and values of each kind', async () => {
    renderPage(<Harness start={[{ match: 'all', rules: [{ field: 'city', op: 'contains', value: '' }] }, { match: 'all', rules: [{ field: 'name', op: 'set' }] }]} />, { definition, session: member });
    await choose('Group 1 matches', 'Any of these');
    expect(shown()[0]!.match).toBe('any');
    expect(shown()[1]!.match).toBe('all');
    await userEvent.type(screen.getByLabelText('Group 1 filter 1 value'), 'x');
    expect(shown()[0]!.rules[0]!.value).toBe('x');

    await choose('Group 1 filter 1 field', 'Stage');
    expect(shown()[0]!.rules[0]).toEqual({ field: 'stage', op: 'in', value: '', values: [] });
    await choose('Group 1 filter 1 values', 'New');
    await userEvent.keyboard('{Escape}');
    expect(shown()[0]!.rules[0]!.values).toEqual(['new']);

    await choose('Group 1 filter 1 field', 'Tags');
    await userEvent.type(screen.getByLabelText('Group 1 filter 1 values'), 'vip, ,gold');
    expect(shown()[0]!.rules[0]!.values).toEqual(['vip', 'gold']);
    expect(screen.getByLabelText('Group 1 filter 1 values')).toHaveValue('vip, ,gold');
    await choose('Group 1 filter 1 how', 'has none of');
    expect(screen.getByLabelText('Group 1 filter 1 values')).toHaveValue('');

    await choose('Group 1 filter 1 field', 'Score');
    await choose('Group 1 filter 1 how', 'is between');
    expect(screen.getByLabelText('Group 1 filter 1 from')).toHaveAttribute('type', 'number');
    await userEvent.type(screen.getByLabelText('Group 1 filter 1 to'), '9');
    await userEvent.type(screen.getByLabelText('Group 1 filter 1 from'), '1');
    expect(shown()[0]!.rules[0]!.values).toEqual(['1', '9']);
    await choose('Group 1 filter 1 how', 'is at least');
    expect(screen.getByLabelText('Group 1 filter 1 value')).toHaveAttribute('type', 'number');

    await choose('Group 1 filter 1 field', 'Added');
    await choose('Group 1 filter 1 how', 'is between');
    expect(screen.getByLabelText('Group 1 filter 1 from')).toHaveAttribute('type', 'date');

    await choose('Group 1 filter 1 field', 'Opted out of WhatsApp');
    expect(screen.queryByLabelText('Group 1 filter 1 value')).toBeNull();

    await userEvent.click(screen.getAllByRole('button', { name: 'Add filter' })[1]!);
    expect(shown()[1]!.rules).toHaveLength(2);
    expect(shown()[0]!.rules).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'Remove group 2 filter 1' }));
    expect(shown()[1]!.rules).toEqual([{ field: 'city', op: 'contains', value: '' }]);
    expect(shown()[0]!.rules).toHaveLength(1);
    await userEvent.click(screen.getAllByRole('button', { name: 'Remove group' })[0]!);
    expect(shown()).toHaveLength(1);
  });

  it('treats an unknown field as text and stops at the limits', async () => {
    const many: Group[] = Array.from({ length: 10 }, () => ({ match: 'all' as const, rules: [{ field: 'name', op: 'set' }, { field: 'name', op: 'set' }] }));
    many[0] = { match: 'all', rules: [{ field: 'shoe', op: 'contains', value: '' }, { field: 'name', op: 'set' }] };
    renderPage(<Harness start={many} />, { definition, session: member });
    expect(screen.getByRole('button', { name: 'Add group' })).toBeDisabled();
    for (const b of screen.getAllByRole('button', { name: 'Add filter' })) expect(b).toBeDisabled();
    await userEvent.click(screen.getByLabelText('Group 1 filter 1 how'));
    expect(await screen.findByRole('option', { name: 'does not contain' })).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await userEvent.click(screen.getByLabelText('Group 1 filter 1 field'));
    expect(screen.getAllByRole('option')).toHaveLength(25);
  });
});

describe('Audiences, more', () => {
  it('shows every kind of list row, opens one, goes back and deletes one', async () => {
    const plain = record({ name: 'Picked', description: 'By hand', kind: 'list', mode: 'odd', rules: '' }, { id: 'a2' });
    const all = record({ name: 'All', kind: 'crm', mode: 'growing', rules: '[]', owner: 'x@acme.com', memberCount: 4 }, { id: 'a3' });
    const api = mockApi({
      [`GET ${API}/m/audiences`]: page([plain, all]),
      [`DELETE ${API}/m/audiences/a2`]: {},
      [`GET ${API}/audiences/a3/members`]: { items: [], total: 0, page: 1, pageSize: 25, list: all },
    });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    expect(await screen.findByText('By hand')).toBeInTheDocument();
    expect(screen.getByText('Hand-picked')).toBeInTheDocument();
    expect(screen.getByText('Everyone')).toBeInTheDocument();
    expect(screen.getByText('Live add-only')).toBeInTheDocument();
    expect(screen.getAllByText('—').length).toBeGreaterThanOrEqual(3);
    await userEvent.click(screen.getByText('All'));
    expect(await screen.findByText('Nobody is in this list yet.')).toBeInTheDocument();
    expect(screen.getByText('0 people right now')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Back to lists' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Picked' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Delete Picked' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${API}/m/audiences/a2`)).toHaveLength(1));
    await waitFor(() => expect(api.to(`GET ${API}/m/audiences`).length).toBeGreaterThanOrEqual(3));
  });

  it('makes a hand-picked list without filters, and can be cancelled', async () => {
    const picked = record({ name: 'Picked', kind: 'list', mode: 'live', rules: '[]' }, { id: 'a9' });
    const api = mockApi({
      [`GET ${API}/m/audiences`]: page([]),
      [`GET ${API}/staff`]: { items: [{ email: 'boss@acme.com', name: 'Boss', role: 'owner' }], total: 1 },
      [`POST ${API}/m/audiences`]: picked,
      [`POST ${API}/audiences/a9/refresh`]: { list: picked },
      [`GET ${API}/audiences/a9/members`]: { items: [], total: 0, page: 1, pageSize: 25, list: picked },
    });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'New list' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'New list' }));
    await userEvent.click(screen.getByLabelText(/^Hand-picked/));
    expect(screen.queryByRole('button', { name: 'Preview' })).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await userEvent.type(screen.getByLabelText('List name'), 'Picked');
    await userEvent.type(screen.getByLabelText('Description'), '  VIPs ');
    await userEvent.click(screen.getByLabelText('Owner'));
    await userEvent.click(await screen.findByRole('button', { name: 'Clear' }));
    await userEvent.click(screen.getByRole('button', { name: 'Create list' }));
    expect(await screen.findByText('Pick who owns this list')).toBeInTheDocument();
    await choose('Owner', /Boss/);
    await userEvent.click(screen.getByRole('button', { name: 'Create list' }));
    expect(await screen.findByText('Nobody is in this list yet.')).toBeInTheDocument();
    expect((api.to(`POST ${API}/m/audiences`)[0]?.body as { values: unknown }).values).toMatchObject({ kind: 'list', rules: '[]', description: 'VIPs', owner: 'boss@acme.com', match: 'all' });
  });

  it('combines groups, refuses an unfinished preview and shows a failed one', async () => {
    const api = mockApi({ [`GET ${API}/m/audiences`]: page([]), [`POST ${API}/audiences/preview`]: { status: 400, body: { error: 'Too many filters' } } });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'New list' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add group' }));
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    expect(await screen.findByText('Group 1, filter 1: Type what to look for')).toBeInTheDocument();
    expect(api.to(`POST ${API}/audiences/preview`)).toHaveLength(0);
    await userEvent.type(screen.getByLabelText('Group 1 filter 1 value'), 'pune');
    await userEvent.click(screen.getByRole('button', { name: 'Add group' }));
    await userEvent.type(screen.getByLabelText('Group 2 filter 1 value'), 'goa');
    await choose('Groups combine with', 'Any group (or)');
    await userEvent.click(screen.getByLabelText(/^Contacts from the CRM/));
    await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
    expect(await screen.findByText('Too many filters')).toBeInTheDocument();
    expect(api.to(`POST ${API}/audiences/preview`)[0]?.body).toMatchObject({ kind: 'crm', match: 'any' });
  });

  it('shows a members error and nothing when the list is gone', async () => {
    mockApi({ [`GET ${API}/m/audiences`]: page([pune]), [`GET ${API}/audiences/a1/members`]: { status: 500, body: { error: 'Members are not available' } } });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Pune contacts'));
    expect(await screen.findByText('Members are not available')).toBeInTheDocument();
  });

  it('renders nothing when the answer has no list', async () => {
    const api = mockApi({ [`GET ${API}/m/audiences`]: page([pune]), [`GET ${API}/audiences/a1/members`]: { items: [], total: 0, page: 1, pageSize: 25 } });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Pune contacts'));
    await waitFor(() => expect(api.to(`GET ${API}/audiences/a1/members`)).toHaveLength(1));
    await waitFor(() => expect(screen.queryByText('Pune contacts')).toBeNull());
    expect(screen.queryByRole('button', { name: 'Back to lists' })).toBeNull();
  });

  it('refreshes, searches, pages, duplicates and handles failures on a live list', async () => {
    const bare = record({ name: 'Ravi' }, { id: 'c3' });
    const marked = { ...asha, mark: 'manual' };
    let refreshOk = false;
    const api = mockApi({
      [`GET ${API}/m/audiences`]: page([pune]),
      [`GET ${API}/audiences/a1/members`]: (c: { query: URLSearchParams }) => (c.query.get('q') === 'zz'
        ? { items: [], total: 0, page: 1, pageSize: 25, counts, list: pune }
        : { items: [marked, bare], total: 60, page: Number(c.query.get('page')), pageSize: 25, list: pune }),
      [`POST ${API}/audiences/a1/refresh`]: () => (refreshOk ? { list: pune } : { status: 409, body: { error: 'Refresh is already running' } }),
      [`POST ${API}/audiences/a1/duplicate`]: { list: record({ name: 'Copy', mode: 'fixed' }, { id: 'a5' }) },
      [`GET ${API}/audiences/a5/members`]: { items: [], total: 0, page: 1, pageSize: 25, list: record({ name: 'Copy', mode: 'fixed' }, { id: 'a5' }) },
    });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Pune contacts'));
    expect(await screen.findByText('Asha (added)')).toBeInTheDocument();
    expect(screen.getByText('60 people right now')).toBeInTheDocument();
    expect(screen.getAllByText('—')).toHaveLength(5);
    await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    expect(await screen.findByText('Refresh is already running')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('Refresh is already running')).toBeNull();
    refreshOk = true;
    await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(api.to(`GET ${API}/audiences/a1/members`).length).toBeGreaterThanOrEqual(2));

    expect(screen.getByText('Page 1 of 3')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Previous' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(await screen.findByText('Page 2 of 3')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Previous' }));
    expect(await screen.findByText('Page 1 of 3')).toBeInTheDocument();

    await userEvent.click(screen.getAllByRole('button', { name: 'Remove' })[0]!);
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await userEvent.type(screen.getByLabelText('Search people'), 'zz');
    expect(await screen.findByText('No one matches that search.')).toBeInTheDocument();
    expect(screen.getByText('1 with email · 0 opted out')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Duplicate' }));
    let dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Duplicate' }));
    dialog = screen.getByRole('dialog');
    const name = within(dialog).getByLabelText('Name of the copy');
    expect(name).toHaveValue('Pune contacts (fixed)');
    await userEvent.clear(name);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Duplicate' }));
    expect(await within(dialog).findByText('Give the list a name')).toBeInTheDocument();
    await userEvent.type(name, 'Copy');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Duplicate' }));
    expect(await screen.findByRole('heading', { name: 'Copy' })).toBeInTheDocument();
    expect(api.to(`POST ${API}/audiences/a1/duplicate`)[0]?.body).toMatchObject({ name: 'Copy' });
  });

  it('searches candidates, unpicks one and closes the dialog', async () => {
    const bob = record({ name: 'Bob', email: 'bob@example.com' }, { id: 'c2' });
    const noMail = record({ name: 'Cy' }, { id: 'c4' });
    mockApi({
      [`GET ${API}/m/audiences`]: page([pune]),
      [`GET ${API}/audiences/a1/members`]: { items: [asha], total: 1, page: 1, pageSize: 25, counts, list: pune },
      [`GET ${API}/audiences/a1/candidates`]: (c: { query: URLSearchParams }) => (c.query.get('q') ? { items: [], total: 0, page: 1, pageSize: 25 } : { items: [bob, noMail], total: 2, page: 1, pageSize: 25 }),
    });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Pune contacts'));
    await userEvent.click(await screen.findByRole('button', { name: 'Add people' }));
    const dialog = screen.getByRole('dialog');
    const cy = await within(dialog).findByLabelText('Cy');
    await userEvent.click(cy);
    expect(within(dialog).getByRole('button', { name: 'Add 1' })).toBeInTheDocument();
    await userEvent.click(cy);
    expect(within(dialog).getByRole('button', { name: 'Add' })).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Search contacts'), 'zz');
    expect(await within(dialog).findByText('No one matches that search.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('says when everyone eligible is already in', async () => {
    mockApi({
      [`GET ${API}/m/audiences`]: page([pune]),
      [`GET ${API}/audiences/a1/members`]: { items: [asha], total: 1, page: 1, pageSize: 25, counts, list: pune },
      [`GET ${API}/audiences/a1/candidates`]: { items: [], total: 0, page: 1, pageSize: 25 },
    });
    renderPage(<Audiences title="Audiences" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Pune contacts'));
    await userEvent.click(await screen.findByRole('button', { name: 'Add people' }));
    expect(await screen.findByText('Everyone eligible is already in this list.')).toBeInTheDocument();
  });
});

describe('GroupsEditor, empty values', () => {
  it('offers the contact origins of the organization', async () => {
    const own = { ...member, orgs: [{ ...member.orgs[0]!, setup: { currency: 'INR', lists: { 'contact-origins': [{ value: 'trade-fair', label: 'Trade fair' }, { value: 'other', label: 'Other' }] } } }] };
    renderPage(<Harness start={[{ match: 'all', rules: [{ field: 'origin', op: 'in' }] }]} />, { definition, session: own });
    await choose('Group 1 filter 1 values', 'Trade fair');
    expect(shown()[0]!.rules[0]!.values).toEqual(['trade-fair']);
    expect(screen.queryByRole('option', { name: 'Website' })).toBeNull();
  });

  it('starts filters that have no values yet and edits the right one', async () => {
    renderPage(<Harness start={[{ match: 'all', rules: [
      { field: 'name', op: 'contains' }, { field: 'stage', op: 'in' }, { field: 'tags', op: 'in' }, { field: 'score', op: 'between' }, { field: 'createdAt', op: 'between' },
    ] }]} />, { definition, session: member });
    expect(screen.getByLabelText('Group 1 filter 1 value')).toHaveValue('');
    expect(screen.getByLabelText('Group 1 filter 3 values')).toHaveValue('');
    await userEvent.type(screen.getByLabelText('Group 1 filter 4 from'), '2');
    await userEvent.type(screen.getByLabelText('Group 1 filter 5 to'), '2026-01-02');
    expect(shown()[0]!.rules[3]!.values).toEqual(['2', '']);
    expect(shown()[0]!.rules[4]!.values).toEqual(['', '2026-01-02']);
    expect(shown()[0]!.rules[0]).toEqual({ field: 'name', op: 'contains' });
    await choose('Group 1 filter 2 values', 'Lost');
    expect(shown()[0]!.rules[1]!.values).toEqual(['lost']);
  });
});

describe('own contact fields', () => {
  it('can be filtered, and one taken off the list keeps its name', async () => {
    mockApi({ [`GET ${API}/contact-fields`]: { items: [{ key: 'size', label: 'Shoe size' }] } });
    const seen: Group[][] = [];
    function Held() {
      const [groups, setGroups] = useState<Group[]>([{ match: 'all', rules: [{ field: 'own:gone', op: 'set', value: '', values: [] }] }]);
      seen.push(groups);
      return <GroupsEditor groups={groups} onChange={setGroups} />;
    }
    renderPage(<Held />, { definition, session: member });
    expect(screen.getByText('gone')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText(/1 field$/));
    await userEvent.click(await screen.findByRole('option', { name: 'Shoe size' }));
    expect(seen.at(-1)![0]!.rules[0]).toMatchObject({ field: 'own:size', op: 'contains' });
    expect(await screen.findByText('Shoe size')).toBeInTheDocument();
  });
});
