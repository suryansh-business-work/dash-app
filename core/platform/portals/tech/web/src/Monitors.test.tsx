import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { MonitorRow, MonitorState } from './api.ts';
import { emptyPage, M, noMeetings, options, TECH } from './fixtures.ts';
import { Incidents } from './Incidents.tsx';
import { Monitors } from './Monitors.tsx';

const nothing: MonitorState = { up: null, since: null, checkedAt: null, status: null, ms: 0, error: null, certificate: null };
const monitor = (id: string, name: string, state: Partial<MonitorState>, enabled = true): MonitorRow => ({
  ...record({ name, url: `https://${id}.example.com`, enabled }, { id }),
  state: { ...nothing, ...state }, uptime: { day: 100, week: 99.5, month: null, quarter: null }, averageMs: state.up ? 120 : null, days: [null, 100],
});
const at = '2026-12-19T10:00:00Z';
const shop = monitor('shop', 'Shop', { up: true, since: at, checkedAt: at, status: 200, ms: 120, certificate: { issuer: 'Example CA', validTo: '2027-03-01T00:00:00Z', daysLeft: 72 } });
const api = monitor('api', 'API', { up: false, since: at, checkedAt: at, error: 'It did not answer in time.' });
const all = [shop, api, monitor('docs', 'Docs', {}), monitor('old', 'Old site', {}, false)];

describe('Monitors', () => {
  const open = () => renderPage(<Monitors title="Monitors" />, options());

  it('lists what works, what is down, paused and waiting', async () => {
    mockApi({ [`GET ${TECH}/monitors`]: { items: all, max: 50 }, [`GET ${M}/monitors`]: emptyPage });
    open();
    const table = await screen.findByRole('table', { name: 'Uptime' });
    const row = (name: string) => within(within(table).getByRole('button', { name: `Details: ${name}` }).closest('tr')!);
    expect(row('Shop').getByText('Works')).toBeInTheDocument();
    expect(row('Shop').getByText('120 ms')).toBeInTheDocument();
    expect(row('API').getByText('It did not answer in time.')).toBeInTheDocument();
    expect(row('Docs').getByText('Not checked yet')).toBeInTheDocument();
    expect(row('Old site').getByText('Paused')).toBeInTheDocument();
    expect(screen.getByText('Up to 50')).toBeInTheDocument();
  });

  it('opens one monitor and checks it now', async () => {
    const detail = {
      monitor: shop, incidents: [record({ title: 'Shop is down', status: 'resolved' }, { id: 'i1' })],
      checks: [{ at, ok: true, ms: 120, status: 200, error: null }, { at: '2026-12-19T09:00:00Z', ok: false, ms: 10, status: null, error: 'No route to it.' }],
    };
    const calls = mockApi({ [`GET ${TECH}/monitors`]: { items: all, max: 50 }, [`GET ${M}/monitors`]: emptyPage, [`GET ${TECH}/monitors/shop`]: detail, [`POST ${TECH}/monitors/shop/check`]: detail });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Details: Shop' }));
    const drawer = await screen.findByRole('dialog', { name: 'Shop' });
    expect(await within(drawer).findByText(/72 days left/)).toBeInTheDocument();
    expect(within(drawer).getByText('200 in 120 ms')).toBeInTheDocument();
    expect(within(drawer).getByText('Answered 200')).toBeInTheDocument();
    expect(within(drawer).getByText('No route to it.')).toBeInTheDocument();
    expect(within(drawer).getByText('Shop is down')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Check now' }));
    expect(await screen.findByText('Checked.')).toBeInTheDocument();
    expect(calls.to(`POST ${TECH}/monitors/shop/check`)).toHaveLength(1);
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows a monitor that was never checked, and one that is down', async () => {
    const answers = mockApi({ [`GET ${TECH}/monitors`]: { items: all, max: 50 }, [`GET ${M}/monitors`]: emptyPage, [`GET ${TECH}/monitors/docs`]: { monitor: all[2], checks: [], incidents: [] }, [`GET ${TECH}/monitors/api`]: { monitor: api, checks: [], incidents: [] } });
    const first = open();
    await userEvent.click(await screen.findByRole('button', { name: 'Details: Docs' }));
    expect(await screen.findByText('No incident so far.')).toBeInTheDocument();
    first.unmount();
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Details: API' }));
    const drawer = await screen.findByRole('dialog', { name: 'API' });
    expect(await within(drawer).findByText('It did not answer in time.')).toBeInTheDocument();
    expect(answers.to(`GET ${TECH}/monitors/api`)).toHaveLength(1);
  });
});

describe('Incidents', () => {
  const broken = record({ title: 'Shop is down', status: 'investigating', public: true }, { id: 'i1' });
  const quiet = record({ title: 'Slow search', status: 'resolved', public: false }, { id: 'i2' });
  const update = { id: 'u1', status: 'investigating', message: 'We look into it.', by: 'olga@acme.com', at, edited: true };
  const UPDATES = `${TECH}/incidents/i1/updates`;
  const routes = {
    [`GET ${M}/incidents`]: { ...emptyPage, items: [quiet, broken], total: 2 },
    [`GET ${UPDATES}`]: { incident: broken, updates: [update] },
    [`GET ${TECH}/incidents/i2/updates`]: { incident: quiet, updates: [] },
    [`GET ${TECH}/meetings`]: noMeetings,
    [`GET ${M}/incident-actions`]: emptyPage,
    [`GET ${TECH}/status/mails/i1`]: { items: [{ id: 'm1', to: 'ana@example.com', subject: 'Shop is down', status: 'failed', error: 'The address does not exist.', by: 'olga@acme.com', at }] },
    [`GET ${TECH}/status/mails/i2`]: { items: [] },
  };
  const open = () => renderPage(<Incidents title="Incidents" />, options());

  it('shows the open incident first and posts an update', async () => {
    const calls = mockApi({ ...routes, [`POST ${UPDATES}`]: { incident: broken, updates: [update] } });
    open();
    expect(await screen.findByText('We look into it.')).toBeInTheDocument();
    expect(screen.getByText(/olga@acme.com · edited/)).toBeInTheDocument();
    expect(await screen.findByText('The address does not exist.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Post an update' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Post' }));
    expect(await within(dialog).findByText('Say what is known, in at most 2000 characters.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByLabelText('The incident is now'));
    await userEvent.click(await screen.findByRole('option', { name: 'Identified' }));
    await userEvent.type(within(dialog).getByLabelText('What to tell people'), 'A disk is full.');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Post' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(calls.to(`POST ${UPDATES}`)[0]?.body).toEqual({ status: 'identified', message: 'A disk is full.' });
    expect(calls.to(`GET ${UPDATES}`)).toHaveLength(2);
  });

  it('says why it happened, and keeps what is left to do', async () => {
    const DO = `${M}/incident-actions`;
    const why = record({ ...broken.values, category: 'capacity', systems: ['database'], rootCause: 'The disk was full.' }, { id: 'i1' });
    const todo = (id: string, title: string, more: object) => record({ title, incident: 'i1', status: 'open', ...more }, { id });
    const items = [todo('a1', 'More disk', { dueDate: '2020-01-01', owner: 'ravi@acme.com' }), todo('a2', 'An alarm', {}), todo('a3', 'Tell the team', { status: 'done' })];
    const calls = mockApi({
      ...routes, [`GET ${M}/incidents`]: { ...emptyPage, items: [why], total: 1 },
      [`GET ${DO}`]: (call: { query: URLSearchParams }) => (call.query.get('f.incident') === 'i1' ? { ...emptyPage, items, total: 3 } : emptyPage), [`PUT ${DO}/a1`]: {}, [`PUT ${DO}/a3`]: {}, [`POST ${DO}`]: {},
    });
    open();
    expect(await screen.findByText('The disk was full.')).toBeInTheDocument();
    expect(screen.getAllByText('Too much load').length).toBeGreaterThan(0);
    const table = await screen.findByRole('table', { name: 'Follow-ups of this incident' });
    expect(within(table).getByText('Late')).toBeInTheDocument();
    for (const name of ['Done: More disk', 'Open again: Tell the team']) {
      await waitFor(() => expect(screen.getByRole('button', { name })).toBeEnabled());
      await userEvent.click(screen.getByRole('button', { name }));
    }
    await waitFor(() => expect(calls.to(`PUT ${DO}/a3`)).toHaveLength(1));
    expect(calls.to(`PUT ${DO}/a1`)[0]?.body).toMatchObject({ values: { title: 'More disk', status: 'done' }, version: 1 });
    await userEvent.click(screen.getByRole('button', { name: 'Add a follow-up' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    for (const owner of ['', 'ana@acme.com']) {
      await userEvent.click(screen.getByRole('button', { name: 'Add a follow-up' }));
      const dialog = within(await screen.findByRole('dialog'));
      await userEvent.type(dialog.getByLabelText(/What to do/), 'Test it');
      if (owner) await userEvent.type(dialog.getByLabelText('Who does it'), owner);
      await userEvent.click(dialog.getByRole('button', { name: 'Add' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    expect(calls.to(`POST ${DO}`).map((c) => (c.body as { values: object }).values)).toEqual([null, 'ana@acme.com'].map((owner) => ({ title: 'Test it', owner, dueDate: null, incident: 'i1', status: 'open' })));
  });

  it('corrects and deletes an update', async () => {
    const calls = mockApi({ ...routes, [`PUT ${UPDATES}/u1`]: { updates: [] }, [`DELETE ${UPDATES}/u1`]: { updates: [] } });
    open();
    const entry = (await screen.findByText('We look into it.')).closest('article')!;
    await userEvent.click(within(entry).getByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).queryByLabelText('The incident is now')).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('What to tell people'), ' Again.');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(calls.to(`PUT ${UPDATES}/u1`)[0]?.body).toEqual({ message: 'We look into it. Again.' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    for (const answer of ['Cancel', 'Delete']) {
      await userEvent.click(within(entry).getByRole('button', { name: 'Delete' }));
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    expect(await screen.findByText('Deleted.')).toBeInTheDocument();
    expect(calls.to(`DELETE ${UPDATES}/u1`)).toHaveLength(1);
  });

  it('changes the incident, and says when visitors do not see it', async () => {
    mockApi(routes);
    open();
    await userEvent.click(await screen.findByLabelText('Incident'));
    await userEvent.click(await screen.findByRole('option', { name: 'Slow search' }));
    expect(await screen.findByText(/not on the status page/)).toBeInTheDocument();
    expect(screen.getByText('No update yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Post an update' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('opens the newest when all are over, and shows no updates card without incidents', async () => {
    const calls = mockApi({ ...routes, [`GET ${M}/incidents`]: { ...emptyPage, items: [quiet], total: 1 } });
    const first = open();
    expect(await screen.findByText('No update yet.')).toBeInTheDocument();
    first.unmount();
    calls.set(`GET ${M}/incidents`, emptyPage);
    open();
    await waitFor(() => expect(calls.to(`GET ${M}/incidents`)).toHaveLength(4));
    expect(screen.queryByLabelText('Incident')).not.toBeInTheDocument();
  });
});
