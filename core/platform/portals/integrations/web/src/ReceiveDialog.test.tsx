import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ReceiveDialog } from './ReceiveDialog.tsx';
import type { InboundAddress } from './api.ts';
import type { Connection } from './types.ts';

const POST = 'POST /api/o/acme/connections/w1/inbound';
const line = (provider: string): Connection => ({
  id: 'w1',
  provider,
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
});

const address = (a: Partial<InboundAddress>): InboundAddress => ({ url: 'https://x.example/a', verifyToken: null, signed: null, lastAt: null, messages: true, reports: true, automatic: false, ...a });

describe('Receive messages', () => {
  it('shows the address and the verify token, copies them and makes a new address', async () => {
    const api = mockApi({ [POST]: address({ url: 'https://integrations.dashapp.cloud/api/inbound/w1/tok', verifyToken: 'tok', signed: false }) });
    renderPage(<ReceiveDialog org="acme" connection={line('wapi')} onClose={() => undefined} />);
    const user = userEvent.setup();
    const write = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue();
    expect(await screen.findByLabelText('Address')).toHaveValue('https://integrations.dashapp.cloud/api/inbound/w1/tok');
    expect(screen.getByRole('heading', { name: 'Receive messages and delivery reports · Main line' })).toBeInTheDocument();
    expect(screen.getByText(/What people write then reaches your portals/)).toHaveTextContent('Messages then show whether they were delivered, read or failed, and why.');
    expect(screen.getByText(/subscribe to “messages”/)).toBeInTheDocument();
    expect(screen.getByText(/Add the app secret/)).toBeInTheDocument();
    expect(screen.getByText('Nothing has arrived yet.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Copy verify token' }));
    expect(write).toHaveBeenCalledWith('tok');
    expect(await screen.findByText('Copied.')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'New address' }));
    await user.click(screen.getByRole('button', { name: 'Keep it' }));
    await user.click(screen.getByRole('button', { name: 'New address' }));
    await user.click(screen.getByRole('button', { name: 'Make a new one' }));
    expect(await screen.findByRole('button', { name: 'New address' })).toBeInTheDocument();
    await vi.waitFor(() => expect(api.calls.filter((c) => c.method === 'POST').map((c) => c.body)).toEqual([{ renew: false }, { renew: true }]));
  });

  it('says when the last post came, and has no token for other providers', async () => {
    mockApi({ [POST]: address({ lastAt: '2026-12-18T10:00:00Z' }) });
    renderPage(<ReceiveDialog org="acme" connection={line('new-provider')} onClose={() => undefined} />);
    expect(await screen.findByText(/^Last post:/)).toBeInTheDocument();
    expect(screen.queryByLabelText('Verify token')).not.toBeInTheDocument();
    expect(screen.queryByText(/app secret/)).not.toBeInTheDocument();
    expect(screen.getByText('Add the address as a webhook in your provider’s settings.')).toBeInTheDocument();
  });

  it('shows an email provider where to send delivery reports, and the key it lacks', async () => {
    mockApi({ [POST]: address({ messages: false, signed: false }) });
    renderPage(<ReceiveDialog org="acme" connection={line('resend')} onClose={() => undefined} />);
    expect(await screen.findByRole('heading', { name: 'Receive delivery reports · Main line' })).toBeInTheDocument();
    expect(screen.getByText(/choose email\.delivered/)).toBeInTheDocument();
    expect(screen.getByText(/Add the webhook secret to this connection/)).toBeInTheDocument();
    expect(screen.queryByText(/What people write/)).not.toBeInTheDocument();
  });

  it('shows a payment gateway what to choose, and that nothing is taken in without the secret', async () => {
    mockApi({ [POST]: address({ messages: false, reports: false, payments: true, signed: false }) });
    renderPage(<ReceiveDialog org="acme" connection={line('razorpay')} onClose={() => undefined} />);
    expect(await screen.findByRole('heading', { name: 'Receive payment news · Main line' })).toBeInTheDocument();
    expect(screen.getByText(/Finance then hears of every payment/)).not.toHaveTextContent('delivered');
    expect(screen.getByText(/settlement\.processed/)).toBeInTheDocument();
    expect(screen.getByText(/Until then every post is refused/)).toBeInTheDocument();
  });

  it('lets Meta start posting of a social account', async () => {
    const SUBSCRIBE = POST.replace('/inbound', '/social/subscribe');
    const api = mockApi({ [POST]: address({ messages: false, reports: false, social: true, signed: true, verifyToken: 'tok' }), [SUBSCRIBE]: { status: 400, body: { error: 'Switch something on first.' } } });
    renderPage(<ReceiveDialog org="acme" connection={line('instagram')} onClose={() => undefined} />);
    expect(await screen.findByRole('heading', { name: 'Receive comments and chats · Main line' })).toBeInTheDocument();
    expect(screen.getByText(/reach Marketing at once/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Start posting here' }));
    expect(await screen.findByText('Switch something on first.')).toBeInTheDocument();
    api.set(SUBSCRIBE, { fields: ['comments', 'messages'] });
    await userEvent.click(screen.getByRole('button', { name: 'Start posting here' }));
    expect(await screen.findByText('Meta now posts: comments, messages.')).toBeInTheDocument();
  });

  it('asks nothing of a person when the provider is told with every message', async () => {
    mockApi({ [POST]: address({ messages: false, automatic: true, signed: true }) });
    renderPage(<ReceiveDialog org="acme" connection={line('twilio-sms')} onClose={() => undefined} />);
    expect(await screen.findByText(/Nothing to set up/)).toBeInTheDocument();
    expect(screen.queryByRole('list')).not.toBeInTheDocument();
    expect(screen.queryByText(/to this connection \(Edit\)/)).not.toBeInTheDocument();
  });

  it('says why there is no address', async () => {
    mockApi({ [POST]: { status: 403, body: { error: 'Only owners can.' } } });
    renderPage(<ReceiveDialog org="acme" connection={line('wati')} onClose={() => undefined} />);
    expect(await screen.findByText('Only owners can.')).toBeInTheDocument();
  });
});
