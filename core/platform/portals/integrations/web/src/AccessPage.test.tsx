import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { AccessPage } from './AccessPage.tsx';
import type { Access } from './types.ts';

const REGISTRY = 'GET /api/integrations/providers';
const ACCESS = 'GET /api/o/acme/managers';
const DELEGATE = 'PUT /api/o/acme/managers/delegates/domains';
const STEP = 'PUT /api/o/acme/managers/step-up';
const CODE = 'POST /api/o/acme/managers/code';

const groups = [
  { id: 'domains', name: 'Domain control', summary: 'DNS records.', slots: ['domains'] },
  { id: 'storage', name: 'Storage', summary: 'Files.', slots: ['storage'] },
];
const owner: Access = { canManage: true, stepUp: false, manages: [], groups: [], delegates: { storage: ['mia@acme.example'] }, members: [{ email: 'mia@acme.example' }, { email: 'raj@acme.example' }] };

function routes(access: Access, extra: Record<string, unknown> = {}) {
  return mockApi({ [REGISTRY]: { groups, slots: [], providers: [] }, [ACCESS]: access, ...extra });
}

describe('Managers and keys', () => {
  it('names the members who manage one kind of connection', async () => {
    const api = routes(owner, { [DELEGATE]: { group: 'domains', emails: [] } });
    renderPage(<AccessPage title="Managers and keys" />);
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: 'Managers and keys' })).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Domain control' })).toHaveTextContent('Owners and admins only');
    expect(screen.getByRole('combobox', { name: 'Storage' })).toHaveTextContent('mia@acme.example');
    api.set(ACCESS, { ...owner, delegates: { domains: ['raj@acme.example'] } });
    await userEvent.click(screen.getByRole('combobox', { name: 'Domain control' }));
    await userEvent.click(screen.getByRole('option', { name: 'raj@acme.example' }));
    expect(await screen.findByText('Domain control: raj@acme.example manage it.')).toBeInTheDocument();
    expect(api.to(DELEGATE)[0]?.body).toEqual({ emails: ['raj@acme.example'] });
    await vi.waitFor(() => expect(api.to(ACCESS)).toHaveLength(2));
    // Taking the last one away says that only owners and admins are left; a refusal is shown.
    await userEvent.keyboard('{Escape}');
    await vi.waitFor(() => expect(screen.getByRole('combobox', { name: 'Domain control' })).toHaveTextContent('raj@acme.example'));
    await userEvent.keyboard('{Escape}');
    await userEvent.click(screen.getByRole('combobox', { name: 'Domain control' }));
    await userEvent.click(screen.getByRole('option', { name: 'raj@acme.example' }));
    expect(await screen.findByText('Domain control: only owners and admins manage it now.')).toBeInTheDocument();
    api.set(DELEGATE, { status: 400, body: { error: 'x@acme.example is not a member of this organization.' } });
    await userEvent.keyboard('{Escape}');
    await userEvent.click(await screen.findByRole('combobox', { name: 'Domain control' }));
    await userEvent.click(screen.getByRole('option', { name: 'raj@acme.example' }));
    const said = await screen.findByText('x@acme.example is not a member of this organization.');
    await userEvent.keyboard('{Escape}');
    await userEvent.click(within(said.closest<HTMLElement>('.MuiAlert-root')!).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('x@acme.example is not a member of this organization.')).not.toBeInTheDocument();
  });

  it('asks for a code before it asks for codes, and before it stops', async () => {
    const api = routes(owner, { [CODE]: { sentTo: 'o•••@acme.example', minutes: 10 }, [STEP]: { stepUp: true } });
    renderPage(<AccessPage title="Managers and keys" />);
    await userEvent.click(await screen.findByRole('switch', { name: 'Ask for a code before keys change' }));
    expect(screen.getByRole('heading', { name: 'Ask for a code' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Turn on' }));
    expect(await screen.findByText('Enter the code from your email.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Email me a code' }));
    expect(await screen.findByText(/A code was sent to o•••@acme.example/)).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Code from your email'), '123456');
    api.set(ACCESS, { ...owner, stepUp: true });
    await userEvent.click(screen.getByRole('button', { name: 'Turn on' }));
    await vi.waitFor(() => expect(api.to(STEP)[0]?.body).toEqual({ on: true, code: '123456' }));
    await vi.waitFor(() => expect(screen.queryByRole('heading', { name: 'Ask for a code' })).not.toBeInTheDocument());
    await vi.waitFor(() => expect(screen.getByRole('switch', { name: 'Ask for a code before keys change' })).toBeChecked());
    // Off again, with a code that does not reach the person.
    await userEvent.click(screen.getByRole('switch', { name: 'Ask for a code before keys change' }));
    expect(screen.getByRole('heading', { name: 'Stop asking for a code' })).toBeInTheDocument();
    api.set(CODE, { status: 400, body: { error: 'Connect an email provider first: the code is sent by email.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Email me a code' }));
    expect(await screen.findByText('Connect an email provider first: the code is sent by email.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('heading', { name: 'Stop asking for a code' })).not.toBeInTheDocument();
  });

  it('stops asking for a code once the code is right', async () => {
    const api = routes({ ...owner, stepUp: true }, { [CODE]: { sentTo: 'o•••@acme.example', minutes: 10 }, [STEP]: { stepUp: false } });
    renderPage(<AccessPage title="Managers and keys" />);
    await userEvent.click(await screen.findByRole('switch', { name: 'Ask for a code before keys change' }));
    await userEvent.type(screen.getByLabelText('Code from your email'), '654321');
    api.set(ACCESS, { ...owner, stepUp: false });
    await userEvent.click(screen.getByRole('button', { name: 'Turn off' }));
    expect(await screen.findByText('Keys no longer ask for a code.')).toBeInTheDocument();
    expect(api.to(STEP)[0]?.body).toEqual({ on: false, code: '654321' });
  });

  it('tells a member what they manage, and a manager when nobody can be named', async () => {
    routes({ canManage: false, stepUp: false, manages: ['domains'], groups: ['domains', 'other'] });
    renderPage(<AccessPage title="Managers and keys" />);
    expect(await screen.findByText('You manage: Domain control, other.')).toBeInTheDocument();
    expect(screen.queryByRole('switch')).not.toBeInTheDocument();
  });

  it('says so when a member manages nothing', async () => {
    routes({ canManage: false, stepUp: false, manages: [], groups: [] });
    renderPage(<AccessPage title="Managers and keys" />);
    expect(await screen.findByText('You manage no connection. Ask an owner or admin.')).toBeInTheDocument();
  });

  it('says that every member is a manager already', async () => {
    routes({ canManage: true, stepUp: false, manages: [], groups: [] });
    renderPage(<AccessPage title="Managers and keys" />);
    expect(await screen.findByText(/Every member is an owner or admin already/)).toBeInTheDocument();
  });

  it('shows what went wrong', async () => {
    mockApi({ [REGISTRY]: { groups, slots: [], providers: [] }, [ACCESS]: { status: 500, body: { error: 'Broken.' } } });
    renderPage(<AccessPage title="Managers and keys" />);
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
  });
});
