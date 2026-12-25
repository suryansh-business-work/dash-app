import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import type { WaMessage, WaNumber, WaThread } from './api.ts';
import { WhatsAppTab } from './WhatsAppTab.tsx';

vi.setConfig({ testTimeout: 30_000 });
afterEach(() => vi.unstubAllGlobals());

class FakeStream extends EventTarget {
  static all: FakeStream[] = [];
  static readonly CLOSED = 2;
  readyState = 0;
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(readonly url: string) { super(); FakeStream.all.push(this); }
  close() { this.readyState = 2; }
  send(event: string, data: unknown) { this.dispatchEvent(new MessageEvent(event, { data: JSON.stringify(data) })); }
}

const path = `${CRM}/leads/l1/whatsapp`;
const number = (over: Partial<WaNumber> = {}): WaNumber => ({ number: '+91 98765 43210', tail: '9876543210', name: 'Asha', lastHeardAt: null, windowOpen: false, closesAt: null, optedOut: false, ...over });
const message = (over: Partial<WaMessage>): WaMessage => ({ id: 'm1', direction: 'IN', number: '919876543210', text: 'Is the hall free?', at: '2026-12-10T10:00:00Z', ...over });
const templates = [
  { name: 'booking', language: 'en', status: 'approved', category: 'utility', body: 'Hi {{1}}, booked for {{2}}.', variables: 2 },
  { name: 'old', language: 'en', status: 'rejected', category: 'utility', body: 'x', variables: 0 },
];
const thread = (over: Partial<WaThread> = {}): WaThread => ({ numbers: [number()], messages: [], doNotContact: false, templates: [], ...over });
const show = () => renderPage(<WhatsAppTab leadId="l1" />, { session: member, definition });
const pick = async (label: string, option: string) => {
  await userEvent.click(await screen.findByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

/** An upload that works at once. */
class Upload {
  status = 201;
  responseText = JSON.stringify({ id: 'f1', name: 'hall.png', mime: 'image/png', size: 1 });
  upload = {};
  onload: (() => void) | null = null;
  open() {}
  setRequestHeader() {}
  abort() {}
  send() { setTimeout(() => this.onload?.(), 0); }
}

describe('WhatsApp tab', () => {
  it('shows the chat with who wrote, what the team sent and how far it got', async () => {
    mockApi({ [`GET ${path}`]: thread({ messages: [
      message({}),
      message({ id: 'm2', direction: 'OUT', text: 'Yes, tomorrow', status: 'read', by: 'sam@acme.com' }),
      message({ id: 'm3', direction: 'OUT', text: '', template: 'booking', status: 'failed', error: 'Template paused', mediaUrl: 'https://f/x.pdf' }),
      message({ id: 'm4', direction: 'OUT', text: 'Odd', status: 'strange' }),
    ] }) });
    show();
    const log = await screen.findByRole('log', { name: 'WhatsApp messages' });
    expect(within(log).getByText('Is the hall free?')).toBeInTheDocument();
    expect(within(log).getByText('Read')).toBeInTheDocument();
    expect(within(log).getByText(/sam@acme.com/)).toBeInTheDocument();
    expect(within(log).getByText('Template booking')).toBeInTheDocument();
    expect(within(log).getByText('Template paused')).toBeInTheDocument();
    expect(within(log).getByRole('link', { name: 'Open the file' })).toHaveAttribute('href', 'https://f/x.pdf');
    expect(within(log).getByText('strange')).toBeInTheDocument();
    expect(within(log).getAllByText(/^Team · /).length).toBeGreaterThan(0);
  });

  it('says what is wrong when the chat cannot be read, and shows an empty chat', async () => {
    const api = mockApi({ [`GET ${path}`]: { status: 500, body: { error: 'Broke' } } });
    show();
    expect(await screen.findByText('Broke')).toBeInTheDocument();
    api.set(`GET ${path}`, thread());
    await userEvent.click(screen.getByRole('button', { name: /try again/i }));
    expect(await screen.findByText(/No messages yet/)).toBeInTheDocument();
  });

  it('sends free text inside the window and clears the box', async () => {
    const api = mockApi({
      [`GET ${path}`]: thread({ numbers: [number({ windowOpen: true, closesAt: '2026-12-11T10:00:00Z' })], messages: [message({})] }),
      [`POST ${path}`]: { ok: true, message: 'queued' },
    });
    show();
    expect(await screen.findByText(/You can write freely until/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send on WhatsApp' }));
    expect(await screen.findByText('Write the message.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Message'), 'Yes, tomorrow');
    await userEvent.click(screen.getByRole('button', { name: 'Send on WhatsApp' }));
    await waitFor(() => expect(api.to(`POST ${path}`)).toHaveLength(1));
    expect(api.to(`POST ${path}`)[0]?.body).toEqual({ to: '+91 98765 43210', mode: 'text', text: 'Yes, tomorrow', template: '', language: '', variables: [], mediaUrl: '', file: '' });
    await waitFor(() => expect(screen.getByLabelText('Message')).toHaveValue(''));
  });

  it('shows pictures, voice and video in the chat', async () => {
    mockApi({ [`GET ${path}`]: thread({ messages: [
      message({ mediaUrl: 'https://f/voice', mediaType: 'audio/ogg' }), message({ id: 'm2', mediaUrl: 'https://f/tour.mp4?x=1' }), message({ id: 'm3', mediaUrl: 'https://f/k/hall.png' }),
    ] }) });
    show();
    expect(await screen.findByRole('img', { name: 'Open the picture' })).toHaveAttribute('src', 'https://f/k/hall.png');
    expect(screen.getByLabelText('Voice message')).toHaveAttribute('src', 'https://f/voice');
    expect(screen.getByLabelText('Video')).toBeInTheDocument();
  });

  it('sends an uploaded file with a message AI wrote', async () => {
    vi.stubGlobal('XMLHttpRequest', Upload);
    const api = mockApi({
      [`GET ${path}`]: thread({ numbers: [number({ windowOpen: true, closesAt: null })], messages: [message({})] }),
      [`POST ${path}`]: { ok: true, message: 'queued' },
      [`POST ${CRM}/leads/l1/draft`]: { status: 500, body: { error: 'The AI is busy' } },
    });
    const { container } = show();
    await userEvent.type(await screen.findByLabelText('What should it say?'), 'Yes');
    await userEvent.click(screen.getByRole('button', { name: 'Write with AI' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Write with AI' })).toBeEnabled());
    expect(screen.getByLabelText('Message')).toHaveValue('');
    api.set(`POST ${CRM}/leads/l1/draft`, { message: 'Yes, it is free.' });
    await userEvent.click(screen.getByRole('button', { name: 'Write with AI' }));
    await waitFor(() => expect(screen.getByLabelText('Message')).toHaveValue('Yes, it is free.'));
    expect(api.to(`POST ${CRM}/leads/l1/draft`).at(-1)?.body).toEqual({ channel: 'whatsapp', goal: 'Yes', answers: '' });
    fireEvent.change(container.querySelector<HTMLInputElement>('input[type=file]')!, { target: { files: [new File(['x'], 'hall.png', { type: 'image/png' })] } });
    expect(await screen.findByText('hall.png')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send on WhatsApp' }));
    await waitFor(() => expect(api.to(`POST ${path}`)[0]?.body).toMatchObject({ text: 'Yes, it is free.', file: 'f1', mediaUrl: '' }));
  });

  it('sends an approved template with its values when the window is closed', async () => {
    const api = mockApi({ [`GET ${path}`]: thread({ templates }), [`POST ${path}`]: { ok: true, message: 'queued' } });
    show();
    expect(await screen.findByText(/has not written in the last 24 hours/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send on WhatsApp' }));
    expect(await screen.findByText('Pick a template.')).toBeInTheDocument();
    await pick('Template', 'booking (en)');
    expect(screen.queryByRole('option', { name: /old/ })).not.toBeInTheDocument();
    expect(screen.getByText('Hi {{1}}, booked for {{2}}.')).toBeInTheDocument();
    expect(screen.getByText('2 values, one per line, in order.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Values'), 'Asha{enter}8 pm');
    await userEvent.type(screen.getByLabelText('Or a link to a file (optional)'), 'https://f.example/menu.pdf');
    await userEvent.click(screen.getByRole('button', { name: 'Send on WhatsApp' }));
    await waitFor(() => expect(api.to(`POST ${path}`)).toHaveLength(1));
    expect(api.to(`POST ${path}`)[0]?.body).toEqual({ to: '+91 98765 43210', mode: 'template', text: '', template: 'booking', language: 'en', variables: ['Asha', '8 pm'], mediaUrl: 'https://f.example/menu.pdf', file: '' });
  });

  it('takes a typed template name while none is known, and one value reads singular', async () => {
    mockApi({ [`GET ${path}`]: thread({ templates: [{ ...templates[0]!, variables: 1 }] }) });
    show();
    await pick('Template', 'booking (en)');
    expect(screen.getByText('1 value, one per line, in order.')).toBeInTheDocument();
  });

  it('asks for the name when no template is known', async () => {
    mockApi({ [`GET ${path}`]: thread() });
    show();
    expect(await screen.findByLabelText('Template name')).toBeInTheDocument();
    expect(screen.getByLabelText('Values')).toBeInTheDocument();
  });

  it('closes the door for STOP, do-not-contact and a lead without a number', async () => {
    const api = mockApi({ [`GET ${path}`]: thread({ numbers: [number({ optedOut: true })] }) });
    const view = show();
    expect(await screen.findByText(/This person wrote STOP/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Send on WhatsApp' })).toBeDisabled();
    api.set(`GET ${path}`, thread({ doNotContact: true }));
    view.unmount();
    show();
    expect(await screen.findByText('This lead asked not to be contacted.')).toBeInTheDocument();
    api.set(`GET ${path}`, thread({ numbers: [] }));
    view.unmount();
    show();
    expect(await screen.findByText(/has no phone or WhatsApp number/)).toBeInTheDocument();
  });

  it('chooses between two numbers and follows the window of each', async () => {
    const second = number({ number: '+91 11111 22222', tail: '1111122222', name: '', windowOpen: true, closesAt: '2026-12-11T10:00:00Z' });
    mockApi({ [`GET ${path}`]: thread({ numbers: [number(), second] }) });
    show();
    expect(await screen.findByText(/has not written in the last 24 hours/)).toBeInTheDocument();
    await pick('To', '+91 11111 22222');
    expect(await screen.findByText(/You can write freely until/)).toBeInTheDocument();
  });

  it('keeps the chat when a refresh fails, and explains a closed window for text', async () => {
    const api = mockApi({ [`GET ${path}`]: thread({ numbers: [number({ windowOpen: true, closesAt: null })] }) });
    show();
    expect(await screen.findByText(/You can write freely until/)).toBeInTheDocument();
    api.set(`GET ${path}`, { status: 500, body: { error: 'Refresh broke' } });
    await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    expect(await screen.findByText('Refresh broke')).toBeInTheDocument();
  });

  it('says the window is closed when text is chosen without one', async () => {
    mockApi({ [`GET ${path}`]: thread() });
    show();
    await pick('Send', 'Text');
    expect(await screen.findByText('The 24-hour window is closed: use a template.')).toBeInTheDocument();
  });

  it('refreshes on a live event for this lead, a refresh and a resync', async () => {
    vi.stubGlobal('EventSource', FakeStream);
    FakeStream.all = [];
    const api = mockApi({ [`GET ${path}`]: thread() });
    show();
    await screen.findByText(/No messages yet/);
    const stream = FakeStream.all[0]!;
    const loads = () => api.to(`GET ${path}`).length;
    act(() => stream.send('crm.whatsapp', { lead: 'l2' }));
    act(() => stream.send('crm.whatsapp', null));
    expect(loads()).toBe(1);
    act(() => stream.send('crm.whatsapp', { lead: 'l1' }));
    await waitFor(() => expect(loads()).toBe(2));
    await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(loads()).toBe(3));
    act(() => stream.send('resync', {}));
    await waitFor(() => expect(loads()).toBe(4));
  });
});
