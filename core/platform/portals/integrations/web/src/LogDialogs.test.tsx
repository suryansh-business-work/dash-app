import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CallRecordsDialog, CallsDialog, DiagnosticsDialog, WebhookLogDialog } from './LogDialogs.tsx';
import type { CallEntry, CallRecord, Connection, WebhookEntry } from './types.ts';

const CHECKS = 'GET /api/o/acme/connections/c1/diagnostics';
const WEBHOOKS = 'GET /api/o/acme/webhooks';
const CALLS = 'GET /api/o/acme/calls';
const RECORDS = 'GET /api/o/acme/connections/c1/call-records';
const AT = Date.parse('2026-12-18T10:00:00Z');

const connection: Connection = {
  id: 'c1',
  provider: 'wati',
  slot: 'whatsapp',
  name: 'Main line',
  config: {},
  secretKeys: [],
  portals: [],
  isDefault: true,
  active: true,
  inUse: true,
  status: 'connected',
  statusMessage: null,
  account: null,
  tokenExpiresAt: null,
  lastTest: null,
  createdAt: null,
  version: 1,
  readable: true,
};
const props = { org: 'acme', connection, onClose: () => undefined };

describe('Diagnostics', () => {
  it('lists every check with its state, and checks again', async () => {
    const api = mockApi({
      [CHECKS]: {
        checks: [
          { id: 'on', state: 'ok', label: 'Switched on and working', detail: '' },
          { id: 'test', state: 'bad', label: 'The last test failed', detail: 'Bad key', at: '2026-12-18T10:00:00Z' },
          { id: 'address', state: 'warn', label: 'Sent, but the provider never posted', detail: '', at: null },
          { id: 'signature', state: 'info', label: 'The provider does not sign its posts', detail: 'The address itself is the secret.' },
        ],
      },
    });
    renderPage(<DiagnosticsDialog {...props} />);
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    expect(await screen.findByText('Switched on and working')).toBeInTheDocument();
    for (const state of ['Good', 'Wrong', 'Look at this', 'Note']) expect(screen.getByTitle(state)).toBeInTheDocument();
    expect(screen.getByText(/^Bad key · .*2026/)).toBeInTheDocument();
    expect(screen.getByText('The address itself is the secret.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Check again' }));
    await vi.waitFor(() => expect(api.to(CHECKS)).toHaveLength(2));
  });

  it('says why it could not check', async () => {
    mockApi({ [CHECKS]: { status: 403, body: { error: 'Only owners can.' } } });
    renderPage(<DiagnosticsDialog {...props} />);
    expect(await screen.findByText('Only owners can.')).toBeInTheDocument();
  });
});

describe('Webhook log', () => {
  const post = (w: Partial<WebhookEntry> & Pick<WebhookEntry, 'id'>): WebhookEntry => ({
    at: AT,
    signature: 'ok',
    result: 'handled',
    error: '',
    messages: 0,
    reports: 1,
    matched: 1,
    unknown: 0,
    size: 200,
    times: 1,
    replays: 0,
    items: [],
    replayable: false,
    ...w,
  });

  it('shows what was posted and what became of it', async () => {
    mockApi({
      [WEBHOOKS]: {
        webhooks: [
          post({ id: 'a', times: 3, replays: 2, items: [{ what: 'report', reference: 'wamid.1', state: 'delivered', who: '+919•••10' }, { what: 'message', reference: 'wamid.2', state: 'text', who: '+918•••11' }, { what: 'payment', reference: 'pay_1', state: 'captured', who: '' }, { what: 'comment', reference: '178', state: 'told', who: 'ravi' }] }),
          post({ id: 'b', result: 'refused', signature: 'bad', error: 'The signature does not match.' }),
        ],
      },
    });
    renderPage(<WebhookLogDialog {...props} />);
    expect(await screen.findByText('Report: delivered · +919•••10 · wamid.1')).toBeInTheDocument();
    expect(screen.getByText('Message: text · +918•••11 · wamid.2')).toBeInTheDocument();
    expect(screen.getByText('Payment news: captured · pay_1')).toBeInTheDocument();
    expect(screen.getByText('Comment: told · ravi · 178')).toBeInTheDocument();
    expect(screen.getByText(/signature checked · posted 3 times · read again 2 times$/)).toBeInTheDocument();
    expect(screen.getByText('Wrong signature')).toBeInTheDocument();
    expect(screen.getByText('The signature does not match.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Read again' })).not.toBeInTheDocument();
  });

  it('filters by what became of a post, and says when there is none', async () => {
    const api = mockApi({ [WEBHOOKS]: { webhooks: [] } });
    renderPage(<WebhookLogDialog {...props} />);
    expect(await screen.findByText('The provider has posted nothing yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Show' }));
    await userEvent.click(screen.getByRole('option', { name: 'Unreadable' }));
    expect(await screen.findByText('No such posts.')).toBeInTheDocument();
    await vi.waitFor(() => expect(api.to(WEBHOOKS).at(-1)?.query.get('result')).toBe('unreadable'));
    expect(api.to(WEBHOOKS)[0]?.query.get('connection')).toBe('c1');
    const asked = api.to(WEBHOOKS).length;
    await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await vi.waitFor(() => expect(api.to(WEBHOOKS).length).toBeGreaterThan(asked));
  });

  it('reads a kept post again and says how that went', async () => {
    const REPLAY = 'POST /api/o/acme/webhooks/a/replay';
    const row = post({ id: 'a', result: 'unknown', signature: 'unchecked', replayable: true });
    const api = mockApi({ [WEBHOOKS]: { webhooks: [row] }, [REPLAY]: { ...row, result: 'handled' } });
    renderPage(<WebhookLogDialog {...props} />);
    const again = await screen.findByRole('button', { name: 'Read again' });
    await userEvent.click(again);
    expect((await screen.findByText('Read again: taken.')).closest('.MuiAlert-root')).toHaveClass('MuiAlert-colorSuccess');
    await vi.waitFor(() => expect(api.to(WEBHOOKS)).toHaveLength(2));
    api.set(REPLAY, row);
    await userEvent.click(screen.getByRole('button', { name: 'Read again' }));
    expect((await screen.findByText('Read again: no such message.')).closest('.MuiAlert-root')).toHaveClass('MuiAlert-colorWarning');
    api.set(REPLAY, { status: 410, body: { error: 'What it said is no longer kept.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Read again' }));
    const gone = await screen.findByText('What it said is no longer kept.');
    await userEvent.click(within(gone.closest<HTMLElement>('.MuiAlert-root')!).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('What it said is no longer kept.')).not.toBeInTheDocument();
  });
});

describe('Provider calls', () => {
  const call = (c: Partial<CallEntry> & Pick<CallEntry, 'id'>): CallEntry => ({ purpose: 'send', method: 'POST', host: 'live.wati.io', path: '/api/v1/send', error: '', status: 200, millis: 120, ok: true, at: AT, ...c });

  it('shows each request, its answer and why it failed', async () => {
    const api = mockApi({ [CALLS]: { calls: [call({ id: '1' }), call({ id: '2', purpose: 'test', status: null, ok: false, error: 'The provider did not answer in time.' })] } });
    renderPage(<CallsDialog {...props} />);
    expect(await screen.findByText(/120 ms · send$/)).toBeInTheDocument();
    expect(screen.getAllByText('POST live.wati.io/api/v1/send')).toHaveLength(2);
    expect(screen.getByText('No answer')).toBeInTheDocument();
    expect(screen.getByText('The provider did not answer in time.')).toBeInTheDocument();
    api.set(CALLS, { calls: [] });
    await userEvent.click(screen.getByRole('switch', { name: 'Only failed' }));
    expect(await screen.findByText('No failed calls.')).toBeInTheDocument();
    expect(api.to(CALLS).map((c) => c.query.get('failed'))).toEqual(['false', 'true']);
  });

  it('says when nothing was asked yet', async () => {
    mockApi({ [CALLS]: { calls: [] } });
    renderPage(<CallsDialog {...props} />);
    expect(await screen.findByText('Nothing was asked of the provider yet.')).toBeInTheDocument();
  });
});

describe('Call records', () => {
  const record = (r: Partial<CallRecord> & Pick<CallRecord, 'id'>): CallRecord => ({ from: '+911', to: '+912', direction: 'outbound', status: 'completed', seconds: 65, cost: 1.5, currency: 'USD', at: '2026-12-18T10:00:00Z', ...r });

  it('shows the calls page by page, and those of one number', async () => {
    const api = mockApi({
      [RECORDS]: {
        records: [record({ id: '1' }), record({ id: '2', to: '+913', seconds: 0, cost: 2, currency: '', at: '', status: 'busy' }), record({ id: '3', to: '+914', cost: null, at: '', direction: '', status: 'failed', seconds: 5 })],
        page: 0,
        more: true,
      },
    });
    renderPage(<CallRecordsDialog {...props} />);
    expect(await screen.findByText('+911 → +912')).toBeInTheDocument();
    expect(screen.getByText(/ · outbound · completed · 1:05 · .*1\.50$/)).toBeInTheDocument();
    expect(screen.getByText('outbound · busy · 0:00 · 2')).toBeInTheDocument();
    expect(screen.getByText('failed · 0:05')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Newer' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Older' }));
    await vi.waitFor(() => expect(api.to(RECORDS).at(-1)?.query.get('page')).toBe('1'));
    await vi.waitFor(() => expect(screen.getByRole('button', { name: 'Newer' })).toBeEnabled());
    await userEvent.click(screen.getByRole('button', { name: 'Newer' }));
    await vi.waitFor(() => expect(api.to(RECORDS).at(-1)?.query.get('page')).toBe('0'));

    api.set(RECORDS, { records: [], page: 0, more: false });
    await userEvent.type(screen.getByLabelText('Calls to'), ' +91999 ');
    await userEvent.type(screen.getByLabelText('Calls from'), '+9111 ');
    await userEvent.click(screen.getByRole('button', { name: 'Find' }));
    expect(await screen.findByText('The carrier has no calls here.')).toBeInTheDocument();
    expect(api.to(RECORDS).at(-1)?.query.get('number')).toBe('+91999');
    expect(api.to(RECORDS).at(-1)?.query.get('from')).toBe('+9111');
    expect(screen.getByRole('button', { name: 'Older' })).toBeDisabled();
  });

  it('opens everything the carrier keeps about one call', async () => {
    const api = mockApi({
      [RECORDS]: { records: [record({ id: 'u/1' }), record({ id: 'u2', to: '+913' })], page: 0, more: false },
      [`${RECORDS}/u%2F1`]: { facts: [{ label: 'Total cost', value: '0.95' }] },
      [`${RECORDS}/u2`]: { status: 400, body: { error: 'The provider told nothing about this call.' } },
    });
    renderPage(<CallRecordsDialog {...props} />);
    const first = await screen.findByRole('button', { name: 'Details of the call to +912' });
    await userEvent.click(first);
    expect(await screen.findByText('Total cost')).toBeInTheDocument();
    expect(screen.getByText('0.95')).toBeInTheDocument();
    expect(first).toHaveAttribute('aria-expanded', 'true');
    await userEvent.click(first);
    expect(screen.queryByText('Total cost')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Details of the call to +913' }));
    expect(await screen.findByText('The provider told nothing about this call.')).toBeInTheDocument();
    expect(api.to(`${RECORDS}/u2`)).toHaveLength(1);
  });
});
