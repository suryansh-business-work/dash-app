import { formatMoney } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member } from './fixtures.ts';
import { choose } from './planner/fixtures.ts';
import { Winback } from './Winback.tsx';
import type { Inactive } from './winbackApi.ts';

vi.setConfig({ testTimeout: 30_000 });
const W = `${API}/winback`;
const NOW = '2026-09-01T10:00:00.000Z';
const person = (id: string, more: Partial<Inactive> = {}): Inactive => ({
  id, contact: id, name: '', email: '', phone: '', city: '', lastSeen: null, days: 1, visits: 0, spent: 0, held: null, calls: 0, lastCall: null, ...more,
});
const call = (outcome: string, text = '') => ({ id: outcome, outcome, text, by: 'sam@acme.com', createdAt: NOW });
const asha = person('a', { name: 'Asha', email: 'asha@example.com', city: 'Pune', lastSeen: NOW, days: 120, visits: 4, spent: 70.5, calls: 2, lastCall: call('no-answer') });
const people = [asha, person('b', { email: 'ben@example.com', lastCall: call('fax'), calls: 1 }), person('c', { phone: '555 0100' }), person('d', { held: 'No email address or phone number is known.' })];
const desk = (items: Inactive[], more = {}) => ({ items, total: items.length, page: 1, pageSize: 25, days: 90, ...more });
const show = (routes: Record<string, unknown> = {}) => {
  const api = mockApi({ [`GET ${W}`]: desk(people), [`GET ${API}/m/audiences`]: { items: [record({ name: 'Come back' }, { id: 'l1' })], total: 1, page: 1, pageSize: 100 }, ...routes });
  renderPage(<Winback title="Win back" />, { definition, session: member });
  return api;
};
const press = async (name: string | RegExp, scope?: HTMLElement) => userEvent.click(await (scope ? within(scope) : screen).findByRole('button', { name }));
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

describe('Win back', () => {
  it('lists who was not seen, and narrows the list', async () => {
    const api = show({ [`GET ${W}`]: desk(people, { total: 30 }) });
    expect(await screen.findByRole('heading', { name: 'Asha' })).toBeInTheDocument();
    expect(screen.getByText('30 people not seen for 90 days')).toBeInTheDocument();
    expect(screen.getByText(/, 120 days ago$/)).toBeInTheDocument();
    expect(screen.getAllByText('Never, known for 1 day')).toHaveLength(3);
    expect(screen.getByText(formatMoney(70.5))).toBeInTheDocument();
    expect(screen.getByText(/: No answer$/)).toBeInTheDocument();
    expect(screen.getByText(/: fax$/)).toBeInTheDocument();
    for (const name of ['ben@example.com', '555 0100', 'Somebody without a name']) expect(screen.getByRole('heading', { name })).toBeInTheDocument();
    expect(screen.getByText('Cannot go on a list. No email address or phone number is known.')).toBeInTheDocument();
    const asked = () => Object.fromEntries(api.to(`GET ${W}`).at(-1)!.query);
    expect(asked()).toEqual({ days: '90', called: '', everyone: 'false', q: '', page: '1' });
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(asked().page).toBe('2'));
    await choose('Calls', 'Never called');
    await userEvent.click(screen.getByRole('switch', { name: 'Also contacts who never bought' }));
    await userEvent.type(screen.getByLabelText('Search'), 'pune');
    const days = screen.getByLabelText('Not seen for (days)');
    await userEvent.clear(days);
    await userEvent.type(days, '30');
    await waitFor(() => expect(asked()).toEqual({ days: '30', called: 'never', everyone: 'true', q: 'pune', page: '1' }));
    await userEvent.clear(days);
    expect(await screen.findByText('Enter 1 to 365 days')).toBeInTheDocument();
    expect(api.to(`GET ${W}`).every((c) => Number(c.query.get('days')) >= 1)).toBe(true);
  });

  it('says when nobody fits and when it cannot load', async () => {
    const api = show({ [`GET ${W}`]: { status: 500, body: { error: 'The desk is away' } } });
    expect(await screen.findByText('The desk is away')).toBeInTheDocument();
    api.set(`GET ${W}`, desk([]));
    await press('Try again');
    expect(await screen.findByText(/^Nobody fits\./)).toBeInTheDocument();
  });

  it('writes down a call and shows the ones before', async () => {
    const api = show({ [`GET ${W}/a/calls`]: { notes: [call('reached', 'Comes on Monday'), call('fax')] }, [`GET ${W}/c/calls`]: { notes: [] }, [`GET ${W}/b/calls`]: { status: 500, body: { error: 'No log' } }, [`POST ${W}/a/calls`]: call('note'), [`POST ${W}/c/calls`]: call('reached') });
    await press('Calls (2)');
    let d = await screen.findByRole('dialog', { name: 'Calls with Asha' });
    expect(await within(d).findByText('Comes on Monday')).toBeInTheDocument();
    expect(within(d).getByText(/fax · sam@acme\.com$/)).toBeInTheDocument();
    await choose('How it went', 'Note, no call', d);
    await press('Write down', d);
    expect(await within(d).findByText('Write the note')).toBeInTheDocument();
    await userEvent.type(within(d).getByLabelText('What was said'), 'Moved away');
    await press('Write down', d);
    expect(await screen.findByText('Written down.')).toBeInTheDocument();
    await gone();
    expect(api.to(`POST ${W}/a/calls`)[0]?.body).toEqual({ outcome: 'note', text: 'Moved away' });
    await press('Write down a call', screen.getByRole('heading', { name: '555 0100' }).parentElement!);
    d = await screen.findByRole('dialog', { name: 'Calls with 555 0100' });
    expect(await within(d).findByText('No calls yet.')).toBeInTheDocument();
    await press('Write down', d);
    await gone();
    expect(api.to(`POST ${W}/c/calls`)[0]?.body).toEqual({ outcome: 'reached', text: '' });
    await press('Calls (1)');
    await press('Cancel', await screen.findByRole('dialog', { name: 'Calls with ben@example.com' }));
    await gone();
    await press('Calls (1)');
    expect(await screen.findByText('No log')).toBeInTheDocument();
  });

  it('makes contacts of all customers', async () => {
    const api = show({ [`POST ${W}/contacts`]: { status: 500, body: { error: 'Not now' } } });
    const go = async (answer: string) => {
      await press('Make contacts of all customers');
      await press(answer, await screen.findByRole('dialog'));
      await gone();
    };
    await go('Cancel');
    expect(api.to(`POST ${W}/contacts`)).toHaveLength(0);
    await go('Make contacts');
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    api.set(`POST ${W}/contacts`, { made: 500, leftOut: 2, left: 30 });
    await go('Make contacts');
    expect(await screen.findByText('500 new contacts, 2 left out. 30 more wait: press it again.')).toBeInTheDocument();
    api.set(`POST ${W}/contacts`, { made: 1, leftOut: 0, left: 0 });
    await go('Make contacts');
    expect(await screen.findByText('1 new contact, 0 left out.')).toBeInTheDocument();
  });

  it('puts the ones picked on a list', async () => {
    const answer = { done: 1, failed: 1, results: [{ id: 'a', ok: true, result: '' }, { id: 'c', ok: false, error: 'Asked not to get offers.' }] };
    const api = show({ [`POST ${W}/audience`]: answer });
    const all = await screen.findByRole('checkbox', { name: 'Pick everybody on this page' });
    await userEvent.click(all);
    expect(all).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Pick Somebody without a name' })).toBeDisabled();
    await userEvent.click(all);
    expect(screen.getByRole('button', { name: 'Put on a list' })).toBeDisabled();
    for (const name of ['Asha', 'ben@example.com', '555 0100', 'ben@example.com']) await userEvent.click(screen.getByRole('checkbox', { name: `Pick ${name}` }));
    await press('Put on a list');
    let d = await screen.findByRole('dialog', { name: 'Put on a list' });
    await press('Cancel', d);
    await gone();
    await press('Put on a list');
    d = await screen.findByRole('dialog', { name: 'Put on a list' });
    await press('Put on the list', d);
    expect(await within(d).findByText('Pick a list')).toBeInTheDocument();
    await choose('List', 'Come back', d);
    await press('Put on the list', d);
    expect(await screen.findByText('Done for 1 person. 1 could not be changed. Asked not to get offers.')).toBeInTheDocument();
    expect(api.to(`POST ${W}/audience`)[0]?.body).toEqual({ ids: ['a', 'c'], audience: 'l1' });
    await gone();
    expect(screen.getByRole('button', { name: 'Put on a list' })).toBeDisabled();
  });
});
