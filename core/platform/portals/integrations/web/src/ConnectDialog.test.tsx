import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { cleanup, fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ConnectDialog } from './ConnectDialog.tsx';
import { fieldProblem } from './schemas.ts';
import type { Connection, Provider, ProviderField, Slot } from './types.ts';

const CREATE = 'POST /api/o/acme/connections';
const UPDATE = 'PUT /api/o/acme/connections/c1';

const token: ProviderField = { key: 'public_token', label: 'Public token (pk.)', secret: false, required: true, pattern: '^pk\\.' };

const mapbox: Provider = {
  id: 'mapbox',
  name: 'Mapbox',
  category: 'maps',
  color: '#000000',
  icon: null,
  auth: 'key',
  summary: 'Mapbox maps and geocoding.',
  docs: 'https://docs.mapbox.com',
  fields: [token],
};

/** A provider with one field of every kind. */
const whatsapp: Provider = {
  id: 'meta-whatsapp',
  name: 'WhatsApp Cloud',
  category: 'whatsapp',
  color: '#25d366',
  icon: 'whatsapp',
  auth: 'key',
  summary: 'Meta WhatsApp Cloud API.',
  docs: 'https://developers.facebook.com/docs/whatsapp',
  setup: ['Create a Meta app.', 'Add WhatsApp to it.'],
  fields: [
    { key: 'access_token', label: 'Access token', secret: true, required: true, help: 'A system user token.' },
    { key: 'phone_id', label: 'Phone number ID', secret: false, required: true, type: 'number', placeholder: '1234' },
    { key: 'region', label: 'Region', secret: false, required: true, type: 'select', options: ['eu', 'us'], default: 'eu' },
    { key: 'webhook', label: 'Webhook URL', secret: false, required: false, type: 'url' },
    { key: 'kind', label: 'Kind', secret: false, required: false, type: 'select' },
  ],
};

const gmail: Provider = {
  id: 'gmail',
  name: 'Gmail',
  category: 'email',
  color: '#ea4335',
  icon: 'gmail',
  auth: 'oauth',
  summary: 'Send as a Google account.',
  docs: 'https://developers.google.com/gmail',
  fields: [{ key: 'client_id', label: 'Client ID', secret: false, required: true }],
};

const whatsappSlot: Slot = { id: 'whatsapp', name: 'WhatsApp', summary: 'Messages' };

const saved: Connection = {
  id: 'c1',
  provider: 'meta-whatsapp',
  slot: 'whatsapp',
  name: 'Sales WhatsApp',
  config: { phone_id: '555', region: 'us' },
  secretKeys: ['access_token'],
  portals: ['crm'],
  isDefault: true,
  active: true,
  inUse: true,
  status: 'connected',
  statusMessage: null,
  account: null,
  tokenExpiresAt: null,
  lastTest: null,
  createdAt: null,
  version: 4,
  readable: true,
};

function open(provider: Provider, extra: Partial<Parameters<typeof ConnectDialog>[0]> = {}) {
  const onSaved = vi.fn();
  const onClose = vi.fn();
  renderPage(<ConnectDialog org="acme" provider={provider} slot={undefined} redirectUri="https://app.dashapp.cloud/oauth" onClose={onClose} onSaved={onSaved} {...extra} />);
  return { onSaved, onClose };
}

describe('Provider field patterns', () => {
  it('match like a JavaScript RegExp, not a whole-value HTML pattern', () => {
    expect(fieldProblem(token, 'pk.eyJ1IjoiYWNtZSJ9.abc')).toBeUndefined();
    expect(fieldProblem(token, 'sk.eyJ1IjoiYWNtZSJ9.abc')).toBe('Public token (pk.) does not look right.');
    expect(fieldProblem(token, '')).toBeUndefined();
    expect(fieldProblem({ ...token, pattern: undefined }, 'anything')).toBeUndefined();
  });

  it('leave a pattern the browser cannot read to the server', () => {
    expect(fieldProblem({ ...token, pattern: '(' }, 'anything')).toBeUndefined();
  });

  it('accepts a valid Mapbox token and refuses a secret one before sending', async () => {
    const api = mockApi({ [CREATE]: { id: 'c1' } });
    const { onSaved } = open(mapbox);
    const input = screen.getByLabelText(/Public token/);
    expect(input).not.toHaveAttribute('pattern');
    fireEvent.change(input, { target: { value: 'sk.secret' } });
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('Public token (pk.) does not look right.')).toBeInTheDocument();
    expect(api.to(CREATE)).toHaveLength(0);
    fireEvent.change(input, { target: { value: 'pk.eyJ1IjoiYWNtZSJ9.abc' } });
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    await vi.waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
    expect(api.to(CREATE)[0]?.body).toMatchObject({ provider: 'mapbox', values: { public_token: 'pk.eyJ1IjoiYWNtZSJ9.abc' } });
  });
});

describe('Kinds of field', () => {
  const of = (type: ProviderField['type']) => ({ ...token, pattern: undefined, type });
  const good = (type: ProviderField['type'], ...values: string[]) => values.map((v) => [v, fieldProblem(of(type), v)]).filter(([, p]) => p);

  it('take an email address, also with a name', () => {
    expect(good('email', 'hi@acme.com', 'Acme Shop <hi@mail.acme.com>')).toEqual([]);
    for (const bad of ['acme.com', '@acme.com', 'a b@acme.com', 'a@b@acme.com', 'a@acme']) expect(fieldProblem(of('email'), bad)).toBe('Enter an email address.');
  });

  it('take a phone number, a server name and a JSON file', () => {
    expect(good('phone', '+91 98765 43210', '(555) 010-9999')).toEqual([]);
    for (const bad of ['12345', 'call me', '+1234567890123456']) expect(fieldProblem(of('phone'), bad)).toBe('Enter a phone number with its country code.');
    expect(good('host', 'mail.example.com', 'localhost', '10.0.0.1', '2001:db8::1')).toEqual([]);
    for (const bad of ['https://mail.example.com', 'mail', '-a.com']) expect(fieldProblem(of('host'), bad)).toBe('Enter a server name like mail.example.com, without https://.');
    expect(good('json', '{"type":"service_account"}')).toEqual([]);
    for (const bad of ['{"type":', '[1]', 'null', '3']) expect(fieldProblem(of('json'), bad)).toBe('Paste the whole JSON file.');
  });

  it('take a link and a number', () => {
    expect(good('url', 'https://acme.com')).toEqual([]);
    expect(fieldProblem(of('url'), 'acme.com')).toBe('Enter a full link starting with https://.');
    expect(good('number', '587', '-1.5')).toEqual([]);
    expect(fieldProblem(of('number'), '58x')).toBe('Enter a number.');
  });

  it('paste a key file into a box, and keep the saved one when it is left blank', async () => {
    const fcm: Provider = { ...mapbox, id: 'fcm', name: 'Firebase', category: 'push', fields: [{ key: 'service_account_json', label: 'Service account', secret: true, required: true, type: 'json', placeholder: '{ … }' }, { key: 'number', label: 'Number', secret: false, required: false, type: 'phone' }] };
    const api = mockApi({ [CREATE]: { id: 'c1' }, [UPDATE]: { id: 'c1' } });
    const first = open(fcm);
    const box = screen.getByLabelText(/Service account/);
    expect(box.tagName).toBe('TEXTAREA');
    expect(box).toHaveAttribute('placeholder', '{ … }');
    expect(screen.getByLabelText(/^Number/)).toHaveAttribute('type', 'tel');
    fireEvent.change(box, { target: { value: '{"half"' } });
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('Paste the whole JSON file.')).toBeInTheDocument();
    fireEvent.change(box, { target: { value: '{"a":1}' } });
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    await vi.waitFor(() => expect(first.onSaved).toHaveBeenCalledOnce());
    cleanup();

    const again = open(fcm, { connection: { ...saved, provider: 'fcm', secretKeys: ['service_account_json'], notes: 'Owned by the app team' } });
    expect(screen.getByLabelText(/Service account/)).toHaveAttribute('placeholder', '••••••••');
    expect(screen.getByLabelText(/Service account/)).not.toBeRequired();
    expect(screen.getByLabelText('Notes')).toHaveValue('Owned by the app team');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(again.onSaved).toHaveBeenCalledOnce());
    expect((api.to(UPDATE)[0]?.body as { values: object }).values).toEqual({ number: '' });
  });
});

describe('Connect dialog', () => {
  it('shows the setup steps and every kind of field, and sends a new connection limited to the ticked portals', async () => {
    const api = mockApi({ [CREATE]: { ...saved, id: 'c9' } });
    const { onSaved } = open(whatsapp, { slot: whatsappSlot });
    expect(screen.getByRole('heading', { name: 'Connect WhatsApp Cloud' })).toBeInTheDocument();
    expect(screen.getByText('Before you start')).toBeInTheDocument();
    expect(screen.getByText('Add WhatsApp to it.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Developer docs/ })).toHaveAttribute('href', 'https://developers.facebook.com/docs/whatsapp');
    expect(screen.queryByLabelText(/Redirect URI/)).not.toBeInTheDocument();
    expect(screen.getByText('A system user token.')).toBeInTheDocument();
    expect(screen.getByLabelText(/Access token/)).toHaveAttribute('type', 'password');
    expect(screen.getByLabelText(/Phone number ID/)).toHaveAttribute('type', 'number');
    expect(screen.getByLabelText(/Phone number ID/)).toHaveAttribute('placeholder', '1234');
    expect(screen.getByLabelText(/Webhook URL/)).toHaveAttribute('type', 'url');
    expect(screen.getByText(/Default for WhatsApp/)).toBeInTheDocument();
    expect(screen.getByText('None ticked: every portal may use it, when it is the default.')).toBeInTheDocument();
    // The select starts on the provider's default.
    await userEvent.click(screen.getByRole('button', { name: 'Advanced options' }));
    await userEvent.click(screen.getByRole('button', { name: 'Where it is used' }));
    expect(screen.getByRole('combobox', { name: /Region/ })).toHaveTextContent('eu');
    await userEvent.click(screen.getByRole('combobox', { name: /Region/ }));
    await userEvent.click(screen.getByRole('option', { name: 'us' }));

    fireEvent.change(screen.getByLabelText(/Connection name/), { target: { value: '  Sales line  ' } });
    fireEvent.change(screen.getByLabelText(/Access token/), { target: { value: 'EAAB' } });
    fireEvent.change(screen.getByLabelText(/Phone number ID/), { target: { value: '42' } });
    await userEvent.click(screen.getByRole('checkbox', { name: 'CRM' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'HR' }));
    expect(screen.getByText('The 2 ticked send through it instead of the default; the others never do.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'HR' }));
    expect(screen.getByText('The 1 ticked send through it instead of the default; the others never do.')).toBeInTheDocument();
    expect(screen.queryByRole('checkbox', { name: 'Integrations' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('switch'));
    expect(screen.getByText(/Never put a key here/)).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Notes'), { target: { value: ' Key changes in May ' } });

    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    await vi.waitFor(() => expect(onSaved).toHaveBeenCalledWith(expect.objectContaining({ id: 'c9' })));
    expect(api.to(CREATE)[0]?.body).toEqual({
      provider: 'meta-whatsapp',
      name: 'Sales line',
      values: { access_token: 'EAAB', phone_id: '42', region: 'us', webhook: '', kind: '' },
      portals: ['crm'],
      isDefault: true,
      notes: 'Key changes in May',
      code: '',
    });
  });

  it('edits a connection: shows saved values, keeps a blank secret and sends the version', async () => {
    const api = mockApi({ [UPDATE]: saved });
    const { onSaved, onClose } = open(whatsapp, { connection: saved });
    expect(screen.getByRole('heading', { name: 'Edit Sales WhatsApp' })).toBeInTheDocument();
    expect(screen.getByText('Default for this slot')).toBeInTheDocument();
    const secret = screen.getByLabelText(/Access token/);
    expect(secret).toHaveValue('');
    expect(secret).toHaveAttribute('placeholder', '••••••••');
    expect(secret).not.toBeRequired();
    expect(screen.getByText('Saved. Leave blank to keep it.')).toBeInTheDocument();
    expect(screen.getByLabelText(/Phone number ID/)).toHaveValue(555);
    await userEvent.click(screen.getByRole('button', { name: 'Advanced options' }));
    await userEvent.click(screen.getByRole('button', { name: 'Where it is used' }));
    expect(screen.getByRole('combobox', { name: /Region/ })).toHaveTextContent('us');
    expect(screen.getByRole('checkbox', { name: 'CRM' })).toBeChecked();
    expect(screen.getByRole('switch')).toBeChecked();

    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(onClose).toHaveBeenCalledOnce();

    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(onSaved).toHaveBeenCalledWith(saved));
    const body = api.to(UPDATE)[0]?.body as { values: Record<string, string>; version: number };
    expect(body.values).not.toHaveProperty('access_token');
    expect(body.values).toMatchObject({ phone_id: '555', region: 'us' });
    expect(body.version).toBe(4);
  });

  it('says which fields are missing, next to them', async () => {
    const api = mockApi({ [CREATE]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { access_token: 'Meta refused this token.' } } } });
    open(whatsapp);
    fireEvent.change(screen.getByLabelText(/Connection name/), { target: { value: ' ' } });
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('Name the connection.')).toBeInTheDocument();
    expect(screen.getByText('Access token is required.')).toBeInTheDocument();
    expect(screen.getByText('Phone number ID is required.')).toBeInTheDocument();
    expect(api.to(CREATE)).toHaveLength(0);
    fireEvent.change(screen.getByLabelText(/Connection name/), { target: { value: 'Main' } });
    fireEvent.change(screen.getByLabelText(/Access token/), { target: { value: 'EAAB' } });
    fireEvent.change(screen.getByLabelText(/Phone number ID/), { target: { value: '42' } });
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('Meta refused this token.')).toBeInTheDocument();
    expect(screen.getByLabelText(/Access token/)).toHaveFocus();
  });

  it('tells the person when someone else saved the connection first', async () => {
    mockApi({ [UPDATE]: { status: 409, body: { error: 'Version conflict' } } });
    const { onSaved } = open(whatsapp, { connection: saved });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Someone else changed this connection. Close and open it again.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled();
    expect(onSaved).not.toHaveBeenCalled();
  });

  it("puts the server's field errors on the fields", async () => {
    mockApi({ [CREATE]: { status: 400, body: { error: 'Check the highlighted fields.', fields: { name: 'Name is taken.', portals: 'Pick a portal that exists.', notes: 'Keep the notes short.' } } } });
    open(mapbox);
    fireEvent.change(screen.getByLabelText(/Public token/), { target: { value: 'pk.ok' } });
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('Check the highlighted fields.')).toBeInTheDocument();
    expect(screen.getByText('Name is taken.')).toBeInTheDocument();
    expect(screen.getByText('Pick a portal that exists.')).toBeInTheDocument();
    expect(screen.getByText('Keep the notes short.')).toBeInTheDocument();
  });

  it('shows a network failure', async () => {
    mockApi({
      [CREATE]: () => {
        throw new Error('Network down');
      },
    });
    open(mapbox);
    fireEvent.change(screen.getByLabelText(/Public token/), { target: { value: 'pk.ok' } });
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('Network down')).toBeInTheDocument();
  });

  it('shows "Saving…" and cannot be closed while it saves', async () => {
    let finish: (value: Response) => void = () => undefined;
    vi.stubGlobal('fetch', () => new Promise<Response>((resolve) => (finish = resolve)));
    const { onClose } = open(mapbox);
    fireEvent.change(screen.getByLabelText(/Public token/), { target: { value: 'pk.ok' } });
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByRole('button', { name: 'Saving…' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeDisabled();
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    expect(onClose).not.toHaveBeenCalled();
    finish(new Response(JSON.stringify(saved), { status: 200 }));
  });

  it('shows a sign-in provider its redirect URI to copy', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } });
    mockApi({});
    open(gmail);
    expect(screen.getByLabelText(/Redirect URI/)).toHaveValue('https://app.dashapp.cloud/oauth');
    expect(screen.queryByText('Before you start')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save and authorize' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Copy the redirect URI' }));
    await vi.waitFor(() => expect(writeText).toHaveBeenCalledWith('https://app.dashapp.cloud/oauth'));
    fireEvent.mouseOver(screen.getByRole('button', { name: 'Copy the redirect URI' }));
    expect(await screen.findByRole('tooltip')).toHaveTextContent('Copied');
    expect(within(screen.getByRole('dialog')).getByText('Send as a Google account.')).toBeInTheDocument();
  });
});

describe('The emailed code', () => {
  it('is asked for when a new key needs one, and goes with the key', async () => {
    const needed = { status: 403, body: { error: 'Ask for a code: it is sent to your email address.', stepUp: true } };
    const api = mockApi({ [UPDATE]: ({ body }: { body: { code?: string } }) => (body.code === '111222' ? saved : needed), 'POST /api/o/acme/managers/code': { sentTo: 'o•••@acme.example', minutes: 10 } });
    const { onSaved } = open(whatsapp, { connection: saved });
    fireEvent.change(screen.getByLabelText(/Access token/), { target: { value: 'EAAB-new' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Email me a code' }));
    expect(await screen.findByText(/A code was sent to o•••@acme.example/)).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Code from your email'), '111222');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
    expect(api.to(UPDATE)[1]?.body).toMatchObject({ code: '111222', values: { access_token: 'EAAB-new' } });
  });

  it('is not asked for when the refusal is about something else', async () => {
    mockApi({ [UPDATE]: { status: 403, body: { error: 'Only owners can.' } } });
    open(whatsapp, { connection: saved });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Only owners can.')).toBeInTheDocument();
    expect(screen.queryByLabelText('Code from your email')).not.toBeInTheDocument();
  });
});
