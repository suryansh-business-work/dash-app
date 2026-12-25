import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { SendTestDialog } from './SendTestDialog.tsx';
import type { Connection, Provider } from './types.ts';

const SEND = 'POST /api/o/acme/connections/c1/send';

const provider = (id: string, category: Provider['category']): Provider => ({
  id,
  name: id === 'slack' ? 'Slack' : 'MSG91 OTP',
  category,
  color: '#000000',
  icon: null,
  auth: 'key',
  summary: '',
  docs: 'https://example.com',
  fields: [],
});

const connection: Connection = {
  id: 'c1',
  provider: 'slack',
  slot: 'chat',
  name: 'Team Slack',
  config: {},
  secretKeys: ['bot_token'],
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

function open(p: Provider) {
  const onSent = vi.fn();
  renderPage(<SendTestDialog org="acme" connection={connection} provider={p} onClose={() => undefined} onSent={onSent} />);
  return onSent;
}

describe('Send a test', () => {
  it('posts a Slack message to a channel and links to it', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Posted.', link: 'https://acme.slack.com/archives/C1/p1' } });
    const onSent = open(provider('slack', 'chat'));
    expect(screen.queryByLabelText(/Template/)).not.toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Channel/), '#alerts');
    await userEvent.type(screen.getByLabelText(/Message/), 'Deploy finished');
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    expect(await screen.findByText(/Posted\./)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open' })).toHaveAttribute('href', 'https://acme.slack.com/archives/C1/p1');
    expect(api.to(SEND)[0]?.body).toEqual({ to: '#alerts', body: 'Deploy finished' });
    expect(onSent).toHaveBeenCalledOnce();
  });

  it('asks an OTP widget only for the phone number', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Sent.' } });
    open(provider('msg91-otp', 'sms'));
    expect(screen.queryByLabelText(/Message/)).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/Template/)).not.toBeInTheDocument();
    expect(screen.getByText('The provider makes the code and sends it; nothing is typed here.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/To \(phone\)/), '+91 98765 43210');
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText(/Sent\./)).toBeInTheDocument();
    expect(api.to(SEND)[0]?.body).toEqual({ to: '+91 98765 43210' });
  });

  it('says what is missing before anything is sent', async () => {
    const api = mockApi({});
    open(provider('slack', 'chat'));
    fireEvent.change(screen.getByLabelText(/^Link/), { target: { value: 'x.example' } });
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    expect(await screen.findAllByText('Fill this in')).toHaveLength(2);
    expect(screen.getByText('Enter a full link starting with https://')).toBeInTheDocument();
    expect(api.to(SEND)).toHaveLength(0);
  });

  it("shows the provider's refusal and does not count it as sent", async () => {
    mockApi({ [SEND]: { ok: false, message: 'Slack: the bot is not in that channel; invite it with /invite first.' } });
    const onSent = open(provider('slack', 'chat'));
    await userEvent.type(screen.getByLabelText(/Channel/), '#private');
    await userEvent.type(screen.getByLabelText(/Message/), 'Hello');
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    expect(await screen.findByText(/the bot is not in that channel/)).toBeInTheDocument();
    expect(onSent).not.toHaveBeenCalled();
  });
});

describe('A sign-in code', () => {
  const CODE = 'POST /api/o/acme/connections/c1/code';

  it('is checked and sent again after it went out', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Sent (sent).', reference: 'req-1' }, [CODE]: { ok: false, message: 'MSG91: OTP not match' } });
    const onSent = open(provider('msg91-otp', 'sms'));
    expect(screen.getByText('This really goes out, and your provider may charge for it.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/To \(phone\)/), { target: { value: '+911' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    const code = await screen.findByLabelText(/Code they received/);
    expect(onSent).toHaveBeenCalledOnce();
    expect(screen.queryByText(/This really goes out/)).not.toBeInTheDocument();
    await userEvent.type(code, '1234 ');
    await userEvent.click(screen.getByRole('button', { name: 'Check code' }));
    expect(await screen.findByText(/OTP not match/)).toBeInTheDocument();

    api.set(CODE, { ok: true, message: 'Sent again.' });
    await userEvent.click(screen.getByRole('combobox', { name: 'Send again by' }));
    await userEvent.click(screen.getByRole('option', { name: 'Call' }));
    await userEvent.click(screen.getByRole('button', { name: 'Send again' }));
    expect(await screen.findByText(/Sent again\./)).toBeInTheDocument();
    expect(api.to(CODE).map((c) => c.body)).toEqual([
      { step: 'check', reference: 'req-1', code: '1234', channel: '' },
      { step: 'resend', reference: 'req-1', code: '1234', channel: 'voice' },
    ]);
    expect(api.to(SEND)).toHaveLength(1);
    api.set(CODE, { status: 429, body: { error: 'Too many codes.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send again' }));
    expect(await screen.findByText(/Too many codes\./)).toBeInTheDocument();
  });

  it('shows "Checking…" while it checks', async () => {
    mockApi({ [SEND]: { ok: true, message: 'Sent.', reference: 'req-1' } });
    open(provider('msg91-otp', 'sms'));
    fireEvent.change(screen.getByLabelText(/To \(phone\)/), { target: { value: '+911' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    fireEvent.change(await screen.findByLabelText(/Code they received/), { target: { value: '1234' } });
    vi.stubGlobal('fetch', () => new Promise<Response>(() => undefined));
    await userEvent.click(screen.getByRole('button', { name: 'Check code' }));
    expect(await screen.findByRole('button', { name: 'Checking…' })).toBeDisabled();
  });
});

describe('A push notification', () => {
  it('goes to one device, with a title and text', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Sent.' } });
    open(provider('fcm', 'push'));
    fireEvent.change(screen.getByLabelText(/Device token/), { target: { value: 'tok' } });
    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'Hi' } });
    fireEvent.change(screen.getByLabelText(/Message/), { target: { value: 'Your order is ready' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText(/Sent\./)).toBeInTheDocument();
    expect(api.to(SEND)[0]?.body).toEqual({ to: 'tok', title: 'Hi', body: 'Your order is ready' });
  });

  it('asks a browser only for its subscription', () => {
    mockApi({});
    open(provider('web-push', 'push'));
    expect(screen.getByLabelText(/Browser subscription/).tagName).toBe('TEXTAREA');
    expect(screen.queryByLabelText('Title')).not.toBeInTheDocument();
    expect(screen.getByText(/gets a push without content/)).toBeInTheDocument();
  });
});

describe('Try a prompt', () => {
  it("asks an AI connection's model and shows its answer", async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'claude-opus-5-5 answered in 1.2 s.', answer: 'Hello from the model.' } });
    open(provider('anthropic', 'ai'));
    expect(screen.getByRole('heading', { name: 'Try a prompt · Team Slack' })).toBeInTheDocument();
    expect(screen.queryByLabelText(/^To/)).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/Prompt/), { target: { value: 'Say hello' } });
    await userEvent.click(screen.getByRole('button', { name: 'Ask' }));
    expect(await screen.findByLabelText('Answer')).toHaveTextContent('Hello from the model.');
    expect(api.to(SEND)[0]?.body).toEqual({ body: 'Say hello' });
  });

  it('shows no answer box when the model gave none', async () => {
    mockApi({ [SEND]: { ok: false, message: 'The key was refused.', answer: null } });
    open(provider('openai', 'ai'));
    fireEvent.change(screen.getByLabelText(/Prompt/), { target: { value: 'Hi' } });
    await userEvent.click(screen.getByRole('button', { name: 'Ask' }));
    expect(await screen.findByText(/The key was refused./)).toBeInTheDocument();
    expect(screen.queryByLabelText('Answer')).not.toBeInTheDocument();
  });
});

describe('Send a test, to team chat', () => {
  it('posts an alert with a title and a link', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Posted.' } });
    open(provider('slack', 'chat'));
    expect(screen.getByText('Shown as an Open button under the message.')).toBeInTheDocument();
    for (const [label, value] of [[/^Channel/, '#a'], [/^Title/, 'Payout failed'], [/^Message/, 'The bank said no.'], [/^Link/, 'https://x.example/1']] as const) {
      fireEvent.change(screen.getByLabelText(label), { target: { value } });
    }
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    await screen.findByText(/Posted./);
    expect(api.to(SEND)[0]?.body).toEqual({ to: '#a', title: 'Payout failed', body: 'The bank said no.', link: 'https://x.example/1' });
  });

  it("posts to Telegram's default chat when no chat is given", async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Posted.' } });
    open(provider('telegram', 'chat'));
    expect(screen.queryByLabelText(/Channel/)).not.toBeInTheDocument();
    expect(screen.getByLabelText(/^Chat/)).not.toBeRequired();
    fireEvent.change(screen.getByLabelText(/Message/), { target: { value: 'Ping' } });
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    expect(await screen.findByText(/Posted./)).toBeInTheDocument();
    expect(api.to(SEND)[0]?.body).toEqual({ body: 'Ping' });
  });

  it('posts to a Telegram chat when one is given', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Posted.' } });
    open(provider('telegram', 'chat'));
    fireEvent.change(screen.getByLabelText(/^Chat/), { target: { value: '@acme' } });
    fireEvent.change(screen.getByLabelText(/Message/), { target: { value: 'Ping' } });
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    await screen.findByText(/Posted./);
    expect(api.to(SEND)[0]?.body).toEqual({ to: '@acme', body: 'Ping' });
  });

  it('asks a Discord webhook only for the message', () => {
    mockApi({});
    open(provider('discord', 'chat'));
    expect(screen.queryByLabelText(/Channel/)).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/^Chat/)).not.toBeInTheDocument();
    expect(screen.getByLabelText(/Message/)).toBeRequired();
  });
});

describe('Send a test, by channel', () => {
  it('rings the agent first, then the customer', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Calling.' } });
    open(provider('exotel', 'voice'));
    fireEvent.change(screen.getByLabelText(/Your phone/), { target: { value: '+911' } });
    fireEvent.change(screen.getByLabelText(/Customer phone/), { target: { value: '+912' } });
    await userEvent.click(screen.getByRole('button', { name: 'Call' }));
    expect(await screen.findByText(/Calling\./)).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Open' })).not.toBeInTheDocument();
    expect(api.to(SEND)[0]?.body).toEqual({ agent: '+911', to: '+912' });
  });

  it('uploads a YouTube video with a title, description and video URL', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Uploaded.' } });
    open(provider('youtube', 'social'));
    expect(screen.getByLabelText(/Description/)).not.toBeRequired();
    expect(screen.getByLabelText(/Video URL/)).toBeRequired();
    expect(screen.queryByLabelText(/^Link/)).not.toBeInTheDocument();
    expect(screen.getByText('A public URL the network can download.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/Video title/), { target: { value: 'Launch' } });
    fireEvent.change(screen.getByLabelText(/Description/), { target: { value: 'Our launch' } });
    fireEvent.change(screen.getByLabelText(/Video URL/), { target: { value: 'https://cdn.acme.com/v.mp4' } });
    await userEvent.click(screen.getByRole('button', { name: 'Publish' }));
    expect(await screen.findByText(/Uploaded\./)).toBeInTheDocument();
    expect(api.to(SEND)[0]?.body).toEqual({ title: 'Launch', body: 'Our launch', mediaUrl: 'https://cdn.acme.com/v.mp4' });
  });

  it('asks Instagram for a public JPEG and no link', () => {
    mockApi({});
    open(provider('instagram', 'social'));
    expect(screen.queryByLabelText(/Video title/)).not.toBeInTheDocument();
    expect(screen.getByLabelText(/Post text/)).toBeRequired();
    expect(screen.getByLabelText(/Image URL/)).toBeRequired();
    expect(screen.getByText('Instagram posts need a public JPEG.')).toBeInTheDocument();
    expect(screen.queryByLabelText(/^Link/)).not.toBeInTheDocument();
  });

  it('lets other networks add a link to a post', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Published.' } });
    open(provider('facebook', 'social'));
    expect(screen.getByLabelText(/Image URL/)).not.toBeRequired();
    fireEvent.change(screen.getByLabelText(/Post text/), { target: { value: 'Hello' } });
    fireEvent.change(screen.getByLabelText(/^Link/), { target: { value: 'https://acme.com' } });
    fireEvent.change(screen.getByLabelText(/Image URL/), { target: { value: 'https://acme.com/a.jpg' } });
    await userEvent.click(screen.getByRole('button', { name: 'Publish' }));
    expect(await screen.findByText(/Published\./)).toBeInTheDocument();
    expect(api.to(SEND)[0]?.body).toEqual({ body: 'Hello', link: 'https://acme.com', mediaUrl: 'https://acme.com/a.jpg' });
  });

  it('sends an email with a subject and no template', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Sent.' } });
    open(provider('resend', 'email'));
    expect(screen.getByLabelText(/To \(email\)/)).toHaveAttribute('type', 'email');
    expect(screen.getByLabelText(/To \(email\)/)).toHaveAttribute('placeholder', 'name@example.com');
    expect(screen.queryByLabelText(/Template/)).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/To \(email\)/), { target: { value: 'a@acme.com' } });
    fireEvent.change(screen.getByLabelText(/Subject/), { target: { value: 'Hi' } });
    fireEvent.change(screen.getByLabelText(/Message/), { target: { value: 'Body' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText(/Sent\./)).toBeInTheDocument();
    expect(api.to(SEND)[0]?.body).toEqual({ to: 'a@acme.com', subject: 'Hi', body: 'Body' });
  });

  it('sends a WhatsApp template with its variables, the message then optional', async () => {
    const api = mockApi({ [SEND]: { ok: true, message: 'Sent.' } });
    open(provider('meta-whatsapp', 'whatsapp'));
    expect(screen.getByLabelText(/To \(phone\)/)).toHaveAttribute('type', 'tel');
    expect(screen.queryByLabelText(/Subject/)).not.toBeInTheDocument();
    expect(screen.getByLabelText(/^Message/)).toBeRequired();
    fireEvent.change(screen.getByLabelText(/To \(phone\)/), { target: { value: '+911' } });
    fireEvent.change(screen.getByLabelText(/^Template/), { target: { value: 'order_ready' } });
    const variables = screen.getByLabelText(/Template variables/);
    expect(variables).not.toBeRequired();
    fireEvent.change(screen.getByLabelText('Template language'), { target: { value: 'hi' } });
    fireEvent.change(screen.getByLabelText(/Header image/), { target: { value: 'https://acme.com/a.jpg' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText(/Sent\./)).toBeInTheDocument();
    expect(api.to(SEND)[0]?.body).toEqual({ to: '+911', template: 'order_ready', language: 'hi', mediaUrl: 'https://acme.com/a.jpg' });
  });

  it('checks a WhatsApp message before it costs anything', async () => {
    const CHECK = 'POST /api/o/acme/connections/c1/preflight';
    const checks = [{ id: 'to', state: 'ok', label: 'The number is complete', detail: '+911' }];
    const api = mockApi({ [CHECK]: { ok: true, checks, cost: { category: 'utility', price: 0.12, count: 1, total: 0.12, currency: 'INR', rate: 'Utility' } } });
    open(provider('meta-whatsapp', 'whatsapp'));
    const check = screen.getByRole('button', { name: 'Check first' });
    expect(check).toBeDisabled();
    fireEvent.change(screen.getByLabelText(/To \(phone\)/), { target: { value: '+911' } });
    await userEvent.click(check);
    expect(await screen.findByText('The number is complete')).toBeInTheDocument();
    expect(screen.getByText(/^It costs .*0\.12 \(Utility\)\.$/)).toBeInTheDocument();
    expect(api.to(CHECK)[0]?.body).toEqual({ to: '+911' });
    // What was checked is not what is written now.
    fireEvent.change(screen.getByLabelText(/^Message/), { target: { value: 'Hi' } });
    expect(screen.queryByText('The number is complete')).not.toBeInTheDocument();
    api.set(CHECK, { ok: true, checks, cost: null });
    await userEvent.click(check);
    expect(await screen.findByText('The number is complete')).toBeInTheDocument();
    expect(screen.queryByText(/^It costs/)).not.toBeInTheDocument();
    api.set(CHECK, { status: 400, body: { error: 'Give one https address.' } });
    await userEvent.click(check);
    expect(await screen.findByText('Give one https address.')).toBeInTheDocument();
  });

  it('shows a failed request, and Close closes', async () => {
    mockApi({ [SEND]: { status: 502, body: { error: 'Provider unreachable' } } });
    const onClose = vi.fn();
    renderPage(<SendTestDialog org="acme" connection={connection} provider={provider('slack', 'chat')} onClose={onClose} onSent={() => undefined} />);
    fireEvent.change(screen.getByLabelText(/Channel/), { target: { value: '#a' } });
    fireEvent.change(screen.getByLabelText(/Message/), { target: { value: 'x' } });
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    expect(await screen.findByText('Provider unreachable')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('shows "Sending…" while it sends', async () => {
    let finish: (value: Response) => void = () => undefined;
    vi.stubGlobal('fetch', () => new Promise<Response>((resolve) => (finish = resolve)));
    open(provider('slack', 'chat'));
    fireEvent.change(screen.getByLabelText(/Channel/), { target: { value: '#a' } });
    fireEvent.change(screen.getByLabelText(/Message/), { target: { value: 'x' } });
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    expect(await screen.findByRole('button', { name: 'Sending…' })).toBeDisabled();
    finish(new Response(JSON.stringify({ ok: true, message: 'Posted.' }), { status: 200 }));
    expect(await screen.findByText(/Posted\./)).toBeInTheDocument();
  });
});
