import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, pick } from '../../fixtures.ts';
import type { ComposeOptions } from './api.ts';
import { ComposeWindow } from './ComposeWindow.tsx';

vi.setConfig({ testTimeout: 30_000 });

const L = `${CRM}/leads/l1`;
let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => { window.removeEventListener('dashapp:notify', onToast); vi.unstubAllGlobals(); });

const options = (over: Partial<ComposeOptions> = {}): ComposeOptions => ({
  templates: [{ id: 't1', name: null, subject: 'Hi', audience: 'any', placeholders: ['promo'], samples: {}, attachments: 2 }],
  variables: { name: 'Blue Cafe' },
  providers: [{ id: 'default', name: 'Default', isDefault: true }, { id: 'ses', name: 'Amazon SES', isDefault: false }],
  to: ['asha@blue.in'],
  subject: '',
  ...over,
});

function compose(contactName?: string) {
  const onClose = vi.fn();
  const onSent = vi.fn();
  renderPage(<ComposeWindow target={{ leadId: 'l1', leadName: 'Blue Cafe', to: 'asha@blue.in', contactName }} onClose={onClose} onSent={onSent} />, { session: member, definition });
  return { onClose, onSent };
}

describe('email compose', () => {
  it('sends through the mailbox that is picked', async () => {
    const api = mockApi({
      [`GET ${L}/compose`]: options({ providers: [{ id: 'default', name: 'Default email connection', isDefault: true }] }),
      [`GET ${CRM}/email-senders`]: { reason: null, senders: [
        { id: 'ses', name: 'Shop mail', account: '', isDefault: true }, { id: 'g2', name: 'Sam', account: 'sam@acme.com', isDefault: false }, { id: 'g3', name: 'hi@acme.com', account: 'hi@acme.com', isDefault: false },
      ] },
      [`POST ${L}/email`]: { ok: true, message: '', log: {} },
    });
    const { onSent } = compose();
    await screen.findByRole('combobox', { name: 'Send through' });
    await waitFor(() => expect(api.to(`GET ${CRM}/email-senders`)).toHaveLength(1));
    await pick('Send through', 'hi@acme.com');
    await pick('Send through', 'Sam (sam@acme.com)');
    fireEvent.click(screen.getByRole('button', { name: 'Simple Text' }));
    fireEvent.change(screen.getByLabelText('Message'), { target: { value: 'Hello' } });
    fireEvent.click(screen.getByRole('button', { name: /^Send/ }));
    await waitFor(() => expect(onSent).toHaveBeenCalled());
    expect(api.to(`POST ${L}/email`)[0]!.body).toMatchObject({ provider: 'g2', body: 'Hello' });
  });

  it('previews a template as its values change, drops stale previews and shows render problems', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((r) => { release = r; });
    let previews = 0;
    const api = mockApi({
      [`GET ${L}/compose`]: options(),
      [`POST ${L}/compose/preview`]: () => {
        previews += 1;
        return previews === 1 ? { subject: '', html: '', errors: ['Unknown variable promo2'], attachments: [] } : { status: 500, body: { error: 'Render failed.' } };
      },
      [`POST ${L}/email`]: { ok: true, message: '', log: {} },
    });
    const real = globalThis.fetch;
    let first = true;
    vi.stubGlobal('fetch', async (input: string, init?: RequestInit) => {
      if (input.endsWith('/compose/preview') && first) { first = false; await gate; throw new Error('Too late.'); }
      return real(input, init);
    });
    const { onClose, onSent } = compose('Asha');
    await screen.findByRole('combobox', { name: 'Template' });
    await pick('Template', 'Untitled template');
    expect(screen.getByText('2 attachments will be sent.')).toBeInTheDocument();
    expect(screen.getByLabelText('promo')).toHaveValue('');
    await waitFor(() => expect(first).toBe(false), { timeout: 2000 });

    fireEvent.change(screen.getByLabelText('promo'), { target: { value: 'X10' } });
    expect(await screen.findByText('Unknown variable promo2', {}, { timeout: 3000 })).toBeInTheDocument();
    release();
    await gate;
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByText('Too late.')).not.toBeInTheDocument();
    expect(api.to(`POST ${L}/compose/preview`).at(-1)!.body).toEqual({ template: 't1', values: { promo: 'X10' } });

    fireEvent.change(screen.getByLabelText('promo'), { target: { value: 'X20' } });
    expect(await screen.findByText('Render failed.', {}, { timeout: 3000 })).toBeInTheDocument();

    await pick('Send through', 'Amazon SES');
    await userEvent.click(screen.getByRole('button', { name: 'Send email' }));
    await waitFor(() => expect(onSent).toHaveBeenCalled());
    expect(onClose).toHaveBeenCalled();
    expect(toasts).toContain('Email queued.');
    expect(api.to(`POST ${L}/email`)[0]!.body).toEqual({
      cc: '', files: [],
      to: 'asha@blue.in', contactName: 'Asha', mode: 'template', template: 't1', values: { promo: 'X20' }, subject: 'Regarding Blue Cafe', body: '', provider: 'ses',
    });
  });

  it('puts the server’s field problems under the fields', async () => {
    mockApi({
      [`GET ${L}/compose`]: options(),
      [`POST ${L}/compose/preview`]: { subject: 'Hi', html: '<p>Hi</p>', errors: [], attachments: [] },
      [`POST ${L}/email`]: { status: 422, body: { error: 'Check the email', fields: { to: 'Enter a valid email', subject: 'Subject is too long', template: 'Template is not active' } } },
    });
    compose();
    await screen.findByRole('combobox', { name: 'Template' });
    await pick('Template', 'Untitled template');
    fireEvent.change(screen.getByLabelText('Subject'), { target: { value: 'A long subject' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send email' }));
    expect(await screen.findByText('Enter a valid email')).toBeInTheDocument();
    expect(screen.getByText('Subject is too long')).toBeInTheDocument();
    expect(screen.getByText('Template is not active')).toBeInTheDocument();
    expect(screen.getByText('Check the email')).toBeInTheDocument();
  });

  it('sends rich text, and shows a refusal without field problems', async () => {
    const api = mockApi({
      [`GET ${L}/compose`]: options({ providers: [] }),
      [`POST ${L}/email`]: () => { throw new TypeError('Mail is paused.'); },
    });
    compose();
    expect(await screen.findByText('No active providers')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Rich Text' }));
    await userEvent.click(screen.getByRole('button', { name: 'Send email' }));
    expect(await screen.findByText('Write the message')).toBeInTheDocument();
    const box = await screen.findByRole('textbox', { name: 'Message' }) as HTMLElement & { editor: { commands: { insertContent: (s: string) => void } } };
    act(() => box.editor.commands.insertContent('Hello there'));
    const to = screen.getByLabelText('To (email)');
    fireEvent.change(to, { target: { value: '' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send email' }));
    expect(await screen.findByText('Enter a valid email address')).toBeInTheDocument();
    fireEvent.change(to, { target: { value: 'team@blue.in' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send email' }));
    expect(await screen.findByText('Mail is paused.')).toBeInTheDocument();
    expect(api.to(`POST ${L}/email`)[0]!.body).toMatchObject({ to: 'team@blue.in', mode: 'rich', body: '<p>Hello there</p>' });
  });

  it('shows options that could not be loaded', async () => {
    mockApi({ [`GET ${L}/compose`]: { status: 500, body: { error: 'Compose is down.' } } });
    compose();
    expect(await screen.findByText('Compose is down.')).toBeInTheDocument();
  });
});
