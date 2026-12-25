import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { ApiKeys } from './ApiKeys.tsx';
import { Errors } from './Errors.tsx';
import { clipboard, emptyPage, M, noMeetings, options, TECH } from './fixtures.ts';
import { Releases } from './Releases.tsx';

const day = [{ day: '2026-12-18', count: 4 }, { day: '2026-12-19', count: 9 }];

describe('Errors', () => {
  const values = {
    title: 'TypeError: total is undefined', status: 'open', count: 13, app: 'shop', page: '/cart', message: 'total is undefined', stack: 'at Cart.tsx:12',
    firstSeenAt: '2026-12-18T08:00:00Z', lastSeenAt: '2026-12-19T08:00:00Z', fingerprint: 'f1',
  };
  const error = record(values, { id: 'e1', version: 3 });
  const ONE = `${TECH}/errors/e1`;
  const routes = {
    [`GET ${TECH}/errors/summary`]: { open: 5, newToday: 2, cameBack: 1, today: 9, usual: 4, days: day },
    [`GET ${M}/error-groups`]: { ...emptyPage, items: [error], total: 1 },
    [`GET ${ONE}`]: { error, days: day },
  };
  const open = async () => {
    renderPage(<Errors title="Errors" />, options());
    await userEvent.click(await screen.findByText(values.title));
    const drawer = await screen.findByRole('dialog', { name: values.title });
    await within(drawer).findByLabelText('Who looks into it');
    return drawer;
  };

  it('shows the days and opens an error with its stack', async () => {
    mockApi(routes);
    const drawer = await open();
    expect(screen.getByText('4 on a usual day')).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Errors per day', hidden: true })).toBeInTheDocument();
    expect(within(drawer).getByText('at Cart.tsx:12')).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Open again' })).not.toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('resolves, assigns, and makes an issue and a bug', async () => {
    const api = mockApi({ ...routes, [`PUT ${ONE}`]: { error }, [`POST ${ONE}/issue`]: { error, issue: {} }, [`POST ${ONE}/bug`]: { error } });
    const drawer = await open();
    for (const button of ['Resolve', 'Ignore', 'Create an issue', 'Create a bug']) {
      await waitFor(() => expect(within(drawer).getByRole('button', { name: button })).toBeEnabled());
      await userEvent.click(within(drawer).getByRole('button', { name: button }));
    }
    expect(await screen.findByText('Resolved. It opens again if it comes back.')).toBeInTheDocument();
    expect(within(drawer).getByRole('button', { name: 'Assign' })).toBeDisabled();
    await userEvent.type(within(drawer).getByLabelText('Who looks into it'), 'ravi@acme.com');
    await waitFor(() => expect(within(drawer).getByRole('button', { name: 'Assign' })).toBeEnabled());
    await userEvent.click(within(drawer).getByRole('button', { name: 'Assign' }));
    await waitFor(() => expect(api.to(`PUT ${ONE}`)).toHaveLength(3));
    expect(api.to(`PUT ${ONE}`).map((c) => c.body)).toEqual([
      { status: 'resolved', version: 3 }, { status: 'ignored', version: 3 }, { assignee: 'ravi@acme.com', version: 3 },
    ]);
    expect(api.to(`POST ${ONE}/issue`)).toHaveLength(1);
    expect(api.to(`POST ${ONE}/bug`)).toHaveLength(1);
  }, 20_000);

  it('offers only what is left to do with a handled error', async () => {
    const done = record({ ...values, status: 'resolved', stack: null, issue: 'x1', bugAt: '2026-12-19T09:00:00Z' }, { id: 'e1', refs: { issue: { id: 'x1', title: 'Cart breaks', deleted: false } } });
    const api = mockApi({ ...routes, [`GET ${ONE}`]: { error: done, days: day }, [`PUT ${ONE}`]: { status: 409, body: { error: 'Somebody changed it.' } } });
    const drawer = await open();
    expect(within(drawer).getByText('Cart breaks')).toBeInTheDocument();
    for (const gone of ['Resolve', 'Create an issue', 'Create a bug']) expect(within(drawer).queryByRole('button', { name: gone })).not.toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Open again' }));
    expect(await screen.findByText('Somebody changed it.')).toBeInTheDocument();
    expect(api.to(`PUT ${ONE}`)[0]?.body).toEqual({ status: 'open', version: 1 });
  });
});

describe('Fix prompts', () => {
  it('copies the words for one error, and for all open ones', async () => {
    const write = clipboard();
    const error = record({ title: 'It broke', status: 'open', count: 1, message: 'x' }, { id: 'e1' });
    const PROMPT = `GET ${TECH}/errors/fix-prompt`;
    const api = mockApi({
      [`GET ${TECH}/errors/summary`]: { open: 1, newToday: 0, cameBack: 0, today: 0, usual: 0, days: day }, [`GET ${M}/error-groups`]: { ...emptyPage, items: [error], total: 1 },
      [`GET ${TECH}/errors/e1`]: { error, days: day }, [PROMPT]: { text: 'Fix it.', errors: 1, open: 1 },
    });
    renderPage(<Errors title="Errors" />, options());
    await userEvent.click(await screen.findByRole('button', { name: 'Copy fix prompt for open errors' }));
    expect(await screen.findByText('Copied. Paste it to your coding assistant.')).toBeInTheDocument();
    await userEvent.click(screen.getByText('It broke'));
    const drawer = await screen.findByRole('dialog', { name: 'It broke' });
    await userEvent.click(await within(drawer).findByRole('button', { name: 'Copy fix prompt' }));
    await waitFor(() => expect(write).toHaveBeenCalledTimes(2));
    expect(write).toHaveBeenCalledWith('Fix it.');
    expect(api.to(PROMPT).map((c) => c.query.get('id'))).toEqual([null, 'e1']);
  });
});

describe('Releases', () => {
  it('shows how the deploy went', async () => {
    const row = { id: 'r1', release: '1.4.0', name: null, environment: 'production', status: 'failed', releaseDate: '2026-12-15', before: 0, after: 0, worse: false, began: [] };
    const deployed = { ...row, id: 'r2', release: '1.5.0', status: 'released', startedAt: '2026-12-15T10:00:00Z', smokeTest: 'passed', services: ['api', 'website'], runUrl: 'https://ci.example.com/7' };
    mockApi({
      [`GET ${TECH}/releases/compare`]: { days: 3, items: [row, deployed, { ...row, id: 'r3', release: '1.6.0', services: ['worker'] }] }, [`GET ${M}/releases`]: emptyPage, [`GET ${TECH}/meetings`]: noMeetings,
      ...Object.fromEntries(['r1', 'r2', 'r3'].map((id) => [`GET ${TECH}/releases/${id}/notes`, { release: record({}), recipients: [], mails: [], canManage: false }])),
    });
    renderPage(<Releases title="Releases" />, options());
    const open = async (release: string) => {
      await userEvent.click(await screen.findByRole('button', { name: `Notes of ${release}, Production` }));
      return within(await screen.findByRole('dialog'));
    };
    const close = async (drawer: Awaited<ReturnType<typeof open>>) => {
      await userEvent.click(drawer.getByRole('button', { name: 'Close' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    const plain = await open('1.4.0');
    expect(plain.queryByText('Deploy')).not.toBeInTheDocument();
    await close(plain);
    const told = await open('1.5.0');
    expect(told.getByText('api, website')).toBeInTheDocument();
    expect(told.getByText('Passed')).toBeInTheDocument();
    expect(told.getByRole('link', { name: 'Open on the build server' })).toHaveAttribute('href', 'https://ci.example.com/7');
    await close(told);
    expect((await open('1.6.0')).getByText('worker')).toBeInTheDocument();
  });

  it('compares the errors before and after each release', async () => {
    const row = { id: 'r1', release: '1.4.0', name: 'Winter', environment: 'production', status: 'released', releaseDate: '2026-12-15', before: 4, after: 40, worse: true, began: [{ id: 'e1', title: 'TypeError', status: 'open' }] };
    mockApi({ [`GET ${TECH}/releases/compare`]: { days: 3, items: [row, { ...row, id: 'r2', release: '1.3.0', name: null, worse: false, began: [] }] }, [`GET ${M}/releases`]: emptyPage });
    renderPage(<Releases title="Releases" />, options());
    const table = await screen.findByRole('table', { name: 'Before and after' });
    const first = within(within(table).getByText('1.4.0 (Winter)').closest('tr')!);
    expect(first.getByText('Rose')).toBeInTheDocument();
    expect(first.getByText('TypeError')).toBeInTheDocument();
    expect(within(table).getByText('3 days after')).toBeInTheDocument();
    expect(within(within(table).getByText('1.3.0').closest('tr')!).getByText('Did not rise')).toBeInTheDocument();
  });
});

describe('API keys', () => {
  const KEYS = `${TECH}/keys`;
  const key = { id: 'k1', name: 'Web shop', use: 'flags', hint: 'x9Qa', createdBy: 'olga@acme.com', createdAt: '2026-12-01T10:00:00Z', lastUsedAt: '2026-12-19T10:00:00Z', revokedAt: null };
  const items = [key, { ...key, id: 'k2', name: 'Old', lastUsedAt: null, revokedAt: '2026-12-10T10:00:00Z' }];
  const open = () => renderPage(<ApiKeys title="API keys" />, options());

  it('makes a key and shows it once', async () => {
    const write = clipboard();
    const api = mockApi({ [`GET ${KEYS}`]: { items, canManage: true }, [`POST ${KEYS}`]: { ...key, key: 'dtk_k3_secret' } });
    open();
    expect(await screen.findByText('Never')).toBeInTheDocument();
    expect(screen.getByText(/api\/tech\/v1\/flags/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New key' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Make key' }));
    expect(await within(dialog).findByText('Say what it is for, in at most 80 characters.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('What it is for'), 'Build server');
    await userEvent.click(within(dialog).getByLabelText('It may'));
    await userEvent.click(await screen.findByRole('option', { name: 'Add releases and app builds' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Make key' }));
    expect(await screen.findByText('dtk_k3_secret')).toBeInTheDocument();
    expect(api.to(`POST ${KEYS}`)[0]?.body).toEqual({ name: 'Build server', use: 'releases' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Copy key' }));
    expect(write).toHaveBeenCalledWith('dtk_k3_secret');
    await userEvent.click(screen.getByRole('button', { name: 'I have copied it' }));
    expect(screen.queryByText('dtk_k3_secret')).not.toBeInTheDocument();
  });

  it('revokes a key after asking', async () => {
    const api = mockApi({ [`GET ${KEYS}`]: { items, canManage: true }, [`DELETE ${KEYS}/k1`]: { status: 204 } });
    open();
    for (const answer of ['Cancel', 'Revoke']) {
      await userEvent.click(await screen.findByRole('button', { name: 'Revoke Web shop' }));
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    expect(await screen.findByText('Revoked.')).toBeInTheDocument();
    expect(api.to(`DELETE ${KEYS}/k1`)).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'New key' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('offers the rate limiter to the platform team alone', async () => {
    mockApi({ [`GET ${KEYS}`]: { items, canManage: true } });
    for (const admin of [false, true]) {
      const { unmount } = renderPage(<ApiKeys title="API keys" />, options(sessionAs('tech', 'owner', 'olga@acme.com', admin)));
      await userEvent.click(await screen.findByRole('button', { name: 'New key' }));
      expect(screen.queryAllByText(/v1\/limits\/check/)).toHaveLength(admin ? 1 : 0);
      await userEvent.click(within(await screen.findByRole('dialog')).getByLabelText('It may'));
      await screen.findByRole('option', { name: 'Add releases and app builds' });
      expect(screen.queryAllByRole('option', { name: 'Ask the rate limiter' })).toHaveLength(admin ? 1 : 0);
      unmount();
    }
  });

  it('shows a member the keys only', async () => {
    mockApi({ [`GET ${KEYS}`]: { items, canManage: false } });
    open();
    expect(await screen.findByText('Works')).toBeInTheDocument();
    expect(screen.getByText(/owners and admins make and revoke keys/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'New key' })).not.toBeInTheDocument();
  });
});
