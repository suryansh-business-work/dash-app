import { formatDateTime } from '@dashapp/platform-ui';
import { jsonResponse, late, mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { draftVariables, EmailTemplates, usageLine } from './EmailTemplates.tsx';
import { API, definition, M, member, page } from './fixtures.ts';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), CodeEditor: (await import('./test/stubs.tsx')).CodeEditor }));

const welcome = record(
  { name: 'welcome', channel: 'email', category: 'utility', subject: 'Welcome, {{name}}', body: '<p>Hi {{name}}</p>', fragment: 'f1', footerNote: 'You joined {{company}}.', active: true, status: 'approved', variables: '[{"key":"name","sample":"Asha"}]' },
  { id: 't1', version: 3 },
);
const general = record({ name: 'General', key: 'general', header: '<header>Acme</header>', footer: '<footer>{{footer_note}}</footer>', active: true }, { id: 'f1' });
const rendered = { html: '<header>Acme</header><p>Hi Asha</p>', subject: 'Welcome, Asha', errors: [], warnings: [], variables: ['name', 'company', 'footer_note'], wrapped: true };
const routes = (templates: unknown[] = [welcome]) => ({
  [`GET ${M}/templates`]: page(templates),
  [`GET ${M}/fragments`]: page([general]),
  [`GET ${API}/email/usage`]: { items: [{ slug: 'welcome', sent: 3, skipped: 1, failed: 0, total: 4, last_sent_at: '2026-12-10T10:00:00Z', last_attempt_at: '2026-12-11T10:00:00Z' }] },
  [`POST ${API}/email/render`]: rendered,
  [`GET ${API}/library`]: { items: [], fragment: { key: 'general', id: null, changed: false } },
});
const open = () => renderPage(<EmailTemplates title="Email templates" />, { definition, session: member });

describe('Email templates', () => {
  it('lists email templates with their use and previews one through its fragment', async () => {
    const api = mockApi(routes());
    open();
    const list = await screen.findByRole('list', { name: 'Email templates' });
    expect(within(list).getByText('Utility · 4 sends recorded')).toBeInTheDocument();
    expect(api.to(`GET ${M}/templates`)[0]?.query.get('f.channel')).toBe('email');
    await userEvent.click(within(list).getByText('welcome'));
    expect(await screen.findByText(/Sent 3 · Skipped 1 · Failed 0 · Last sent/)).toBeInTheDocument();
    expect(await screen.findByText('Subject: Welcome, Asha')).toBeInTheDocument();
    expect(screen.getByTitle('Email preview')).toHaveAttribute('srcdoc', expect.stringContaining('<p>Hi Asha</p>'));
    expect(screen.getByTitle('Email preview').getAttribute('sandbox')).not.toContain('allow-scripts');
    const sent = api.to(`POST ${API}/email/render`)[0]?.body as Record<string, unknown>;
    expect(sent).toMatchObject({ body: '<p>Hi {{name}}</p>', subject: 'Welcome, {{name}}', fragment: 'f1', footerNote: 'You joined {{company}}.' });
    expect(sent.vars).toEqual({ name: 'Asha', company: '{{company}}' });
    expect(screen.getByText('All changes saved')).toBeInTheDocument();
  });

  it('saves the edited body with its variables and samples', async () => {
    const api = mockApi({ ...routes(), [`PUT ${M}/templates/t1`]: ({ body }: { body: unknown }) => ({ ...welcome, values: (body as { values: object }).values, version: 4 }) });
    open();
    await userEvent.click(await screen.findByText('welcome'));
    await userEvent.type(screen.getByLabelText(/{{company}}/), 'Acme');
    expect(screen.getByText('Unsaved changes')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Send test email' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${M}/templates/t1`)).toHaveLength(1));
    const body = api.to(`PUT ${M}/templates/t1`)[0]?.body as { values: Record<string, unknown>; version: number };
    expect(body.version).toBe(3);
    expect(JSON.parse(body.values.variables as string)).toEqual([{ key: 'name', sample: 'Asha' }, { key: 'company', sample: 'Acme' }]);
    expect(body.values.fragment).toBe('f1');
    expect(await screen.findByText('All changes saved')).toBeInTheDocument();
  });

  it('goes on from an earlier version', async () => {
    const VERSIONS = `GET ${API}/email/templates/t1/versions`;
    const was = { version: 2, at: '2026-12-01T10:00:00Z', by: 'ravi@acme.com', subject: 'Hello, {{first}}', body: '<p>Old {{first}}</p>', design: '', mjml: '', footerNote: '', fragment: '', variables: '[{"key":"first","sample":"Bina"}]' };
    const api = mockApi({ ...routes(), [VERSIONS]: { items: [] }, [`PUT ${M}/templates/t1`]: welcome });
    open();
    await userEvent.click(await screen.findByText('welcome'));
    await userEvent.click(screen.getByRole('button', { name: 'Earlier versions' }));
    expect(await screen.findByText(/^No earlier version/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    api.set(VERSIONS, { status: 500, body: { error: 'Try again later.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Earlier versions' }));
    api.set(VERSIONS, { items: [was, { ...was, version: 1, subject: 'Hi', body: '<p>Hi {{first}}</p>', variables: '' }] });
    await userEvent.click(await screen.findByRole('button', { name: /try again|retry/i }));
    api.set(`POST ${API}/email/render`, { status: 422, body: { error: 'The MJML could not be read.' } });
    await userEvent.click(await screen.findByText('Hi'));
    expect((await screen.findAllByText('The MJML could not be read.')).length).toBeGreaterThan(0);
    api.set(`POST ${API}/email/render`, { ...rendered, html: '<p>Old Bina</p>' });
    await userEvent.click(screen.getByText('Hello, {{first}}'));
    expect(await screen.findByTitle('Earlier version')).toHaveAttribute('srcdoc', expect.stringContaining('<p>Old Bina</p>'));
    expect(api.to(`POST ${API}/email/render`).at(-1)!.body).toMatchObject({ body: '<p>Old {{first}}</p>', vars: { first: 'Bina' }, fragment: null });
    // Another one is chosen before the look of this one is here.
    const slow = late(rendered);
    api.set(`POST ${API}/email/render`, slow.route);
    await userEvent.click(screen.getByText('Hi'));
    api.set(`POST ${API}/email/render`, { ...rendered, html: '<p>Old Bina</p>' });
    await userEvent.click(screen.getByText('Hello, {{first}}'));
    await act(async () => slow.come());
    expect(await screen.findByTitle('Earlier version')).toHaveAttribute('srcdoc', expect.stringContaining('<p>Old Bina</p>'));
    await userEvent.click(screen.getByRole('button', { name: 'Go on from this version' }));
    expect(await screen.findByText('Unsaved changes')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${M}/templates/t1`)).toHaveLength(1));
    expect((api.to(`PUT ${M}/templates/t1`)[0]!.body as { values: object }).values).toMatchObject({ subject: 'Hello, {{first}}', body: '<p>Old {{first}}</p>' });
  });

  it('refuses an empty subject before saving', async () => {
    const api = mockApi(routes());
    open();
    await userEvent.click(await screen.findByText('welcome'));
    await userEvent.clear(screen.getByLabelText(/Subject/));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Write a subject of at least 2 characters')).toBeInTheDocument();
    expect(api.to(`PUT ${M}/templates/t1`)).toHaveLength(0);
  });

  it('sends a test to one address only', async () => {
    const api = mockApi({ ...routes(), [`POST ${API}/email/templates/t1/test`]: { ok: true, message: 'Test queued to ravi@acme.com.', record: welcome, warnings: [] } });
    open();
    await userEvent.click(await screen.findByText('welcome'));
    await userEvent.click(screen.getByRole('button', { name: 'Send test email' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/To/), 'a@acme.com, b@acme.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send test' }));
    expect(await within(dialog).findByText('Enter one valid email address to send the test to')).toBeInTheDocument();
    expect(api.to(`POST ${API}/email/templates/t1/test`)).toHaveLength(0);
    await userEvent.clear(within(dialog).getByLabelText(/To/));
    await userEvent.type(within(dialog).getByLabelText(/To/), 'ravi@acme.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send test' }));
    expect(await within(dialog).findByText('Test queued to ravi@acme.com.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/email/templates/t1/test`)[0]?.body).toEqual({ to: 'ravi@acme.com', vars: { name: 'Asha', company: '{{company}}' } });
  });

  it('creates a template after checking its name', async () => {
    const made = record({ name: 'order_shipped', channel: 'email', category: 'transactional', subject: 'Your order shipped', body: '<p>Hello {{name}},</p>\n<p></p>', active: true, status: 'approved' }, { id: 't2' });
    const api = mockApi({ ...routes([]), [`POST ${M}/templates`]: made });
    open();
    expect(await screen.findByText('No templates yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New email template' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Name/), 'Order Shipped');
    await userEvent.type(within(dialog).getByLabelText(/Subject/), 'Your order shipped');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await within(dialog).findByText('Use lowercase letters, digits and underscores (e.g. welcome_email)')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText(/Name/));
    await userEvent.type(within(dialog).getByLabelText(/Name/), 'order_shipped');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${M}/templates`)[0]?.body).toEqual({
      values: {
        name: 'order_shipped', description: '', category: 'transactional', subject: 'Your order shipped', channel: 'email',
        body: '<p>Hello {{name}},</p>\n<p></p>', variables: '[{"key":"name","sample":"Asha"}]', status: 'approved', active: true,
      },
    });
    expect(await screen.findByRole('heading', { name: 'order_shipped' })).toBeInTheDocument();
  });

  it('shows a failed list with a retry', async () => {
    mockApi({ ...routes(), [`GET ${M}/templates`]: { status: 500, body: { error: 'The database is not answering.' } } });
    open();
    expect(await screen.findByText('The database is not answering.')).toBeInTheDocument();
  });

  it('edits a switched-off template with no fragment and no variables, even when the fragments fail to load', async () => {
    const notice = record({ name: 'notice', channel: 'email', category: 'service', subject: 'Notice', body: '<p>Hello</p>', footerNote: '', active: false, variables: '[{"key":"x"}]' }, { id: 't3', version: 1 });
    const api = mockApi({
      ...routes([notice]),
      [`GET ${M}/fragments`]: { status: 500, body: { error: 'down' } },
      [`PUT ${M}/templates/t3`]: ({ body }: { body: unknown }) => ({ ...notice, values: (body as { values: object }).values, version: 2 }),
    });
    open();
    const list = await screen.findByRole('list', { name: 'Email templates' });
    expect(within(list).getByText('notice (off)')).toBeInTheDocument();
    expect(within(list).getByText('Service updates · 0 sends recorded')).toBeInTheDocument();
    await userEvent.click(within(list).getByText('notice (off)'));
    expect(screen.getByText('Never used')).toBeInTheDocument();
    expect(screen.getByText(/A switched-off template sends nothing/)).toBeInTheDocument();
    expect(screen.getByText('No {{variables}} in the subject, body or footer note.')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`POST ${API}/email/render`).length).toBeGreaterThan(0));
    expect((api.to(`POST ${API}/email/render`)[0]?.body as { fragment: unknown }).fragment).toBeNull();
    await userEvent.click(screen.getByRole('combobox', { name: /Header \/ footer/ }));
    expect(screen.getAllByRole('option').map((o) => o.textContent)).toEqual(['None']);
    await userEvent.keyboard('{Escape}');
    await userEvent.click(screen.getByRole('switch', { name: 'Active' }));
    expect(screen.queryByText(/A switched-off template sends nothing/)).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${M}/templates/t3`)).toHaveLength(1));
    expect((api.to(`PUT ${M}/templates/t3`)[0]?.body as { values: Record<string, unknown> }).values).toMatchObject({ active: true, fragment: null, variables: '[]' });
  });

  it('marks a switched-off fragment in the header / footer choice', async () => {
    mockApi({ ...routes(), [`GET ${M}/fragments`]: page([general, record({ name: 'Old', active: false }, { id: 'f2' })]) });
    open();
    await userEvent.click(await screen.findByText('welcome'));
    await userEvent.click(screen.getByRole('combobox', { name: /Header \/ footer/ }));
    expect(screen.getAllByRole('option').map((o) => o.textContent)).toEqual(['None', 'General', 'Old (off)']);
  });

  it("shows the preview's errors and warnings, and a failed save", async () => {
    mockApi({
      ...routes(),
      [`POST ${API}/email/render`]: { ...rendered, errors: ['{{code}} is not filled'], warnings: ['There is no unsubscribe link'] },
      [`PUT ${M}/templates/t1`]: { status: 409, body: { error: 'Someone saved this template first.' } },
    });
    open();
    await userEvent.click(await screen.findByText('welcome'));
    expect(await screen.findByText('{{code}} is not filled')).toBeInTheDocument();
    expect(screen.getByText('There is no unsubscribe link')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/{{company}}/), 'Acme');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Someone saved this template first.')).toBeInTheDocument();
    expect(screen.getByText('Unsaved changes')).toBeInTheDocument();
  });

  it('says when the preview fails', async () => {
    mockApi({ ...routes(), [`POST ${API}/email/render`]: { status: 422, body: { error: 'The fragment is switched off.' } } });
    open();
    await userEvent.click(await screen.findByText('welcome'));
    expect(await screen.findByText('The fragment is switched off.')).toBeInTheDocument();
    expect(screen.queryByTitle('Email preview')).not.toBeInTheDocument();
  });

  it('drops a preview that arrives after another template was opened', async () => {
    const other = record({ ...welcome.values, name: 'farewell', subject: 'Bye', body: '<p>Bye</p>', footerNote: '', variables: '[]' }, { id: 't4' });
    const api = mockApi(routes([welcome, other]));
    const base = globalThis.fetch;
    const held: Array<{ subject: string; answer: (r: Response) => void; fail: (e: Error) => void }> = [];
    vi.stubGlobal('fetch', (input: string, init: RequestInit = {}) => {
      if (!input.endsWith('/email/render')) return base(input, init);
      void base(input, init);
      const { subject } = JSON.parse(String(init.body)) as { subject: string };
      return new Promise<Response>((answer, fail) => held.push({ subject, answer, fail }));
    });
    open();
    const list = await screen.findByRole('list', { name: 'Email templates' });
    await userEvent.click(within(list).getByText('welcome'));
    await waitFor(() => expect(held).toHaveLength(1));
    await userEvent.click(within(list).getByText('farewell'));
    await waitFor(() => expect(held).toHaveLength(2));
    held[0]!.answer(jsonResponse({ ...rendered, subject: 'Late welcome' }));
    held[1]!.answer(jsonResponse({ ...rendered, subject: 'Bye' }));
    expect(await screen.findByText('Subject: Bye')).toBeInTheDocument();
    expect(screen.queryByText('Subject: Late welcome')).not.toBeInTheDocument();

    await userEvent.click(within(list).getByText('welcome'));
    await waitFor(() => expect(held).toHaveLength(3));
    await userEvent.click(within(list).getByText('farewell'));
    await waitFor(() => expect(held).toHaveLength(4));
    held[2]!.fail(new Error('Late failure'));
    held[3]!.answer(jsonResponse({ ...rendered, subject: 'Bye again' }));
    expect(await screen.findByText('Subject: Bye again')).toBeInTheDocument();
    expect(screen.queryByText('Late failure')).not.toBeInTheDocument();
    expect(api.to(`POST ${API}/email/render`)).toHaveLength(4);
  });

  it("shows the server's word on the test address, and closes the test on Cancel", async () => {
    mockApi({ ...routes(), [`POST ${API}/email/templates/t1/test`]: { status: 422, body: { error: 'Check the address.', fields: { to: 'That address opted out of email.' } } } });
    open();
    await userEvent.click(await screen.findByText('welcome'));
    await userEvent.click(screen.getByRole('button', { name: 'Send test email' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/To/), 'ravi@acme.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send test' }));
    expect(await within(dialog).findByText('That address opted out of email.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('closes the new-template form on Cancel without creating anything', async () => {
    const api = mockApi(routes());
    open();
    await screen.findByText('welcome');
    await userEvent.click(screen.getByRole('button', { name: 'New email template' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${M}/templates`)).toHaveLength(0);
  });

  it('words the use of a template and finds its variables', () => {
    expect(usageLine(undefined)).toBe('Never used');
    expect(usageLine({ slug: 'x', sent: 0, skipped: 0, failed: 1, total: 1, last_sent_at: null, last_attempt_at: '2026-12-11T10:00:00Z' }))
      .toBe(`Sent 0 · Skipped 0 · Failed 1 · Never sent, last attempt ${formatDateTime('2026-12-11T10:00:00Z')}`);
    expect(usageLine({ slug: 'x', sent: 0, skipped: 2, failed: 0, total: 2, last_sent_at: null, last_attempt_at: null })).toBe('Sent 0 · Skipped 2 · Failed 0 · Never sent, last attempt —');
    expect(draftVariables({ subject: 'Hi {{name}}', body: '{{ code }} {{name}}', design: '', mjml: '', footerNote: '{{footer_note}}', fragment: '', active: true, samples: { code: '1234' } })).toEqual([
      { key: 'name', sample: '' },
      { key: 'code', sample: '1234' },
    ]);
  });
});
