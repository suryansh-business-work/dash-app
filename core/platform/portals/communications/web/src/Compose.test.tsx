import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { Compose, sentLine } from './Compose.tsx';
import type { ComposeCheck, ProviderTemplate } from './deskApi.ts';
import { API, definition, member } from './fixtures.ts';

const OPTIONS = `GET ${API}/compose`;
const CHECK = `POST ${API}/compose/check`;
const SEND = `POST ${API}/compose/send`;
const CATALOGUE = `GET ${API}/whatsapp/catalogue`;
const own = (id: string, name: string, channel: string, variables: Array<{ key: string; sample: string; description: string }> = []) => ({ id, name, channel, language: 'en', category: 'utility', header: '', variables });
const options = {
  templates: [
    own('t1', 'welcome', 'email', [{ key: 'name', sample: 'Asha', description: '' }, { key: 'link', sample: '', description: 'Where it opens' }, { key: 'extra', sample: '', description: '' }]),
    own('t2', 'bye', 'email'), own('t3', 'reminder', 'sms'),
  ],
  fragments: [{ id: 'f1', name: 'Main', general: true }],
};
const approved: ProviderTemplate = {
  id: 'p1', name: 'order_update', language: 'en', category: 'utility', status: 'approved', reason: '', header: 'image', headerText: '', body: 'Hi {{1}}', footer: 'Acme', buttons: [], variables: ['1'], connection: 'Main', provider: 'meta', updatedAt: '2026-12-10T10:00:00Z',
};
const checked = (more: Partial<ComposeCheck> = {}): ComposeCheck => ({
  ready: true, errors: {}, warnings: [], people: 1, reach: 1, duplicates: 0, wrong: [], optedOut: [], category: 'transactional', cost: null, room: null, sendAt: null, preview: { subject: 'Hello Asha', html: '<p>Hi Asha</p>' }, ...more,
});
const CONNECTIONS = `GET ${API}/channel-connections`;
const base = { [CONNECTIONS]: { items: [], setup: '' }, [OPTIONS]: options, [CATALOGUE]: { items: [approved], counts: { approved: 1 } }, [CHECK]: checked(), [SEND]: { ids: ['m1'], counts: { queued: 1 }, sendAt: null } };
const open = (path = '/o/acme/compose') => renderPage(<Compose title="New message" />, { definition, session: member, path });
const type = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const check = () => userEvent.click(screen.getByRole('button', { name: 'Check and preview' }));
const choose = async (label: string, option: string | RegExp) => {
  await userEvent.click(screen.getByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

class FakeXhr {
  static last: FakeXhr;
  status = 201;
  responseText = '{"id":"f1","name":"plan.pdf","mime":"application/pdf","size":16}';
  upload = {};
  url = '';
  onload: (() => void) | null = null;
  constructor() { FakeXhr.last = this; }
  open(_: string, url: string) { this.url = url; }
  setRequestHeader() {}
  send() {}
}

describe('New message', () => {
  it('checks a typed email, shows it and sends it', async () => {
    const api = mockApi(base);
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    open();
    expect(await screen.findByRole('link', { name: 'See what was sent' })).toHaveAttribute('href', '/o/acme/email-logs');
    type('To', 'asha@acme.com');
    type('Subject', 'Hello {{name}}');
    type('Text', 'Hi');
    type('Copy to (optional)', 'boss@acme.com');
    type('Answers go to (optional)', 'help@acme.com');
    await choose('Kind of message', 'Marketing');
    await choose('Header and footer', 'Main');
    fireEvent.change(screen.getByLabelText('Upload Files'), { target: { files: [new File(['x'], 'plan.pdf', { type: 'application/pdf' })] } });
    expect(FakeXhr.last.url).toBe('/api/o/acme/files?module=messages&field=files');
    await act(async () => FakeXhr.last.onload!());
    expect(screen.getByText(/plan.pdf/)).toBeInTheDocument();
    await check();
    expect(await screen.findByText('Ready for 1 person')).toBeInTheDocument();
    expect(screen.getByText('Subject: Hello Asha')).toBeInTheDocument();
    expect(screen.getByTitle('Email preview').getAttribute('srcdoc')).toContain('<p>Hi Asha</p>');
    const body = {
      channel: 'email', to: 'asha@acme.com', sendAt: '', body: 'Hi', category: 'marketing', subject: 'Hello {{name}}', fragment: 'f1', cc: 'boss@acme.com', bcc: '', replyTo: 'help@acme.com',
      files: [{ id: 'f1', name: 'plan.pdf', mime: 'application/pdf', size: 16 }],
    };
    expect(api.to(CHECK)[0]!.body).toEqual(body);

    const button = screen.getByRole('button', { name: 'Send to 1 person' });
    await userEvent.click(button);
    const ask = within(await screen.findByRole('dialog'));
    expect(ask.getByText('It goes out now and cannot be taken back.')).toBeInTheDocument();
    await userEvent.click(ask.getByRole('button', { name: 'Cancel' }));
    expect(api.to(SEND)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(button);
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('1 on the way.')).toBeInTheDocument();
    expect(api.to(SEND)[0]!.body).toEqual(body);
    await waitFor(() => expect(screen.getByLabelText('To')).toHaveValue(''));
    expect(screen.queryByRole('button', { name: /^Send to/ })).not.toBeInTheDocument();
  });

  it('goes out through a chosen connection', async () => {
    const through = (id: string, name: string, provider: string | null, isDefault = false) => ({ id, name, provider, isDefault });
    const api = mockApi({
      ...base,
      [CONNECTIONS]: { setup: '', items: [
        { slot: 'email', name: 'Email', state: 'working', message: '', choices: [through('c1', 'Main', 'Resend', true), through('c2', 'News', 'Resend')] },
        { slot: 'sms', name: 'SMS', state: 'working', message: '', choices: [through('c3', 'Twilio', 'Twilio', true)] },
      ] },
    });
    open();
    await userEvent.click(await screen.findByRole('combobox', { name: 'Send through' }));
    expect((await screen.findAllByRole('option')).map((o) => o.textContent)).toEqual(['The default connection', 'Main, Resend, default', 'News, Resend']);
    await userEvent.click(screen.getByRole('option', { name: 'News, Resend' }));
    type('To', 'asha@acme.com');
    type('Subject', 'Hi');
    type('Text', 'Hi');
    await check();
    expect(await screen.findByText('Ready for 1 person')).toBeInTheDocument();
    expect(api.to(CHECK)[0]!.body).toMatchObject({ connection: 'c2' });
    // Another channel starts from its default, and one connection is no choice.
    await userEvent.click(screen.getByRole('button', { name: 'SMS' }));
    expect(screen.queryByRole('combobox', { name: 'Send through' })).not.toBeInTheDocument();
    type('Text', 'Hi');
    await check();
    await waitFor(() => expect(api.to(CHECK)).toHaveLength(2));
    expect(api.to(CHECK)[1]!.body).not.toHaveProperty('connection');
  });

  it('goes from the own mailbox of who writes', async () => {
    const box = (id: string, state: string, usual: boolean) => ({ id, provider: 'Gmail', address: `${id}@gmail.com`, state, problem: '', connectedAt: null, usual });
    const api = mockApi({ ...base, [`GET ${API}/my-mailboxes`]: { items: [box('old', 'connected', false), box('asha', 'connected', true)], apps: [], integrations: '' } });
    open();
    await userEvent.click(await screen.findByRole('combobox', { name: 'Send through' }));
    expect((await screen.findAllByRole('option')).map((o) => o.textContent)).toEqual(['The default connection', 'My mailbox (asha@gmail.com)']);
    await userEvent.click(screen.getByRole('option', { name: /^My mailbox/ }));
    type('To', 'ravi@x.com');
    type('Subject', 'Hi');
    type('Text', 'Hi');
    await check();
    expect(await screen.findByText('Ready for 1 person')).toBeInTheDocument();
    expect(api.to(CHECK)[0]!.body).toMatchObject({ connection: 'mine' });
  });

  it('writes what is wrong under the fields, and any change asks for a new check', async () => {
    const errors = { to: 'Not usable: nobody', subject: 'No value for name', body: 'Fill in name', category: 'Choose a category from the list', fragment: 'Choose another', files: 'At most 7 MB' };
    const api = mockApi({ ...base, [CHECK]: checked({ ready: false, errors, people: 0, reach: 0 }) });
    open();
    await screen.findByLabelText('To');
    await check();
    for (const text of ['Say who gets it', 'Write a subject', 'Write a message']) expect(await screen.findByText(text)).toBeInTheDocument();
    expect(api.to(CHECK)).toHaveLength(0);
    type('To', 'nobody');
    type('Subject', '{{name}}');
    type('Text', '{{name}}');
    await check();
    expect(await screen.findByText('Not ready yet. What is wrong is written under the fields.')).toBeInTheDocument();
    for (const text of Object.values(errors)) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Send to/ })).not.toBeInTheDocument();
    type('To', 'a@x.com');
    expect(screen.queryByText('Nobody would get this')).not.toBeInTheDocument();

    api.set(CHECK, { status: 422, body: { error: 'Please correct the fields.', fields: { to: 'Not usable: somebody' } } });
    await check();
    expect(await screen.findByText('Not usable: somebody')).toBeInTheDocument();
    expect(screen.getByText('Please correct the fields.')).toBeInTheDocument();
    api.set(CHECK, () => { throw new Error('The connection was lost.'); });
    await check();
    expect(await screen.findByText(/connection/i)).toBeInTheDocument();
  });

  it('fills a template and tells who opted out, what it costs and when it goes', async () => {
    const left = ['a@x.com', 'b@x.com', 'c@x.com', 'd@x.com', 'e@x.com', 'f@x.com'];
    const at = new Date('2027-01-05T09:30').toISOString();
    const api = mockApi({
      ...base,
      [CHECK]: checked({ people: 8, reach: 2, optedOut: left, cost: 1.5, room: 40, duplicates: 1, sendAt: at, warnings: ['Email sending is paused.'] }),
      [SEND]: { ids: ['m1', 'm2'], counts: { scheduled: 2, skipped: 6, odd: 1 }, sendAt: at },
    });
    open();
    await screen.findByLabelText('To');
    await choose('Start from', 'bye');
    expect(screen.queryByRole('group', { name: 'Values' })).not.toBeInTheDocument();
    await choose('Start from', 'welcome');
    expect(screen.queryByLabelText('Subject')).not.toBeInTheDocument();
    expect(screen.getByText('For example Asha')).toBeInTheDocument();
    expect(screen.getByText('Where it opens')).toBeInTheDocument();
    type('To', left.join(','));
    type('Value of name', 'Asha');
    type('Send at (optional)', '2027-01-05T09:30');
    await check();
    expect(await screen.findByText(/^Ready for 2 people, on /)).toBeInTheDocument();
    expect(api.to(CHECK)[0]!.body).toEqual({ channel: 'email', to: left.join(','), sendAt: at, template: 't1', vars: { name: 'Asha' }, cc: '', bcc: '', replyTo: '', files: [] });
    expect(screen.getByText('Email sending is paused.')).toBeInTheDocument();
    expect(screen.getByText(/Costs about .* · 40 more fit in the daily limit · 1 written twice, sent once/)).toBeInTheDocument();
    expect(screen.getByText(/^6 people opted out .* and 1 more$/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Schedule for 2 people' }));
    const ask = within(await screen.findByRole('dialog'));
    expect(ask.getByText(/You can cancel it before that/)).toBeInTheDocument();
    await userEvent.click(ask.getByRole('button', { name: 'Schedule' }));
    expect(await screen.findByText(`${sentLine({ scheduled: 2, skipped: 6, odd: 1 })}.`)).toBeInTheDocument();
    expect(sentLine({ scheduled: 2, odd: 1 })).toBe('2 scheduled · 1 odd');
  });

  it('says when a template lacks values, and when nobody would get it', async () => {
    const api = mockApi({ ...base, [CHECK]: checked({ ready: false, errors: { vars: 'Fill in the value of link', template: 'This template is switched off' } }) });
    open();
    await screen.findByLabelText('To');
    type('To', 'asha@acme.com');
    await choose('Start from', 'welcome');
    type('Value of name', 'Asha');
    type('Value of extra', 'x');
    await check();
    expect(await screen.findByText('Fill in the value of link')).toBeInTheDocument();
    expect(screen.getByText('This template is switched off')).toBeInTheDocument();
    expect(screen.getByLabelText('Value of name')).toBeValid();
    expect(screen.getByLabelText('Value of link')).toBeInvalid();
    type('Value of link', 'https://acme.com');
    api.set(CHECK, checked({ ready: false, errors: { body: 'The text is too long', vars: 'A value is too long' } }));
    await check();
    expect(await screen.findByText(/The text is too long A value is too long$/)).toBeInTheDocument();
    api.set(CHECK, checked({ reach: 0, optedOut: ['asha@acme.com'] }));
    await check();
    expect(await screen.findByText('Nobody would get this')).toBeInTheDocument();
    expect(screen.getByText('1 person opted out and will not get it: asha@acme.com')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Send to/ })).not.toBeInTheDocument();
  });

  it('opens with an approved WhatsApp template, its values and its picture', async () => {
    const look = { text: 'Hi Asha', header: 'image', headerText: '', footer: 'Acme', buttons: [{ text: 'Track', kind: 'reply' as const, value: '' }], mediaUrl: 'https://acme.com/a.png' };
    const api = mockApi({ ...base, [CHECK]: checked({ preview: look }) });
    open('/o/acme/compose?approved=p1');
    expect(await screen.findByRole('combobox', { name: 'Start from' })).toHaveTextContent('order_update (en, approved)');
    expect(api.to(CATALOGUE)[0]!.query.get('status')).toBe('approved');
    type('To', '+919876543210');
    type('Value of 1', 'Asha');
    type('Address of the image', 'https://acme.com/a.png');
    await check();
    expect(await screen.findByRole('figure', { name: 'WhatsApp preview' })).toHaveTextContent('Hi AshaAcmeTrack');
    expect(api.to(CHECK)[0]!.body).toEqual({ channel: 'whatsapp', to: '+919876543210', sendAt: '', approved: 'p1', vars: { 1: 'Asha' }, mediaUrl: 'https://acme.com/a.png' });
    expect(screen.getByRole('link', { name: 'See what was sent' })).toHaveAttribute('href', '/o/acme/whatsapp-logs');
  });

  it('says when the template is not approved any more, and sends a typed SMS instead', async () => {
    const api = mockApi({ ...base, [CHECK]: checked({ preview: { text: 'Hi', header: '', headerText: '', footer: '', buttons: [], mediaUrl: '' } }) });
    open('/o/acme/compose?approved=gone');
    expect(await screen.findByText('That template is not approved any more. Choose another.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'SMS' }));
    await userEvent.click(screen.getByRole('button', { name: 'SMS' }));
    expect(screen.queryByText(/not approved any more/)).not.toBeInTheDocument();
    expect(screen.queryByLabelText('Subject')).not.toBeInTheDocument();
    type('To', '+919876543210');
    type('Text', 'Hi');
    await check();
    expect(await screen.findByRole('figure')).toHaveTextContent('Hi');
    expect(api.to(CHECK)[0]!.body).toEqual({ channel: 'sms', to: '+919876543210', sendAt: '', body: 'Hi', category: 'transactional' });
    await userEvent.click(screen.getByRole('button', { name: 'Email' }));
    expect(await screen.findByLabelText('Subject')).toBeInTheDocument();
  });

  it('says when the templates do not load', async () => {
    const down = { status: 500, body: { error: 'The database is not answering.' } };
    const api = mockApi({ ...base, [OPTIONS]: down, [CATALOGUE]: { status: 500, body: { error: 'No templates now.' } } });
    open();
    expect(await screen.findByText('The database is not answering.')).toBeInTheDocument();
    api.set(OPTIONS, options);
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await userEvent.click(await screen.findByRole('button', { name: 'WhatsApp' }));
    expect(await screen.findByText('No templates now.')).toBeInTheDocument();
    api.set(CATALOGUE, { items: [], counts: {} });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByLabelText('To')).toBeInTheDocument();
  });
});
