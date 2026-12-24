import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CallingPage } from './CallingPage.tsx';
import type { Agent, VobizApp, VobizNumber } from './types.ts';

const LIST = 'GET /api/o/acme/connections';
const AGENTS = 'GET /api/o/acme/calling/agents';
const SAVE = 'PUT /api/o/acme/calling/agents/mia%40acme.example';
const RUN = 'POST /api/o/acme/connections/v1/run';

const agent = (email: string, more: Partial<Agent> = {}): Agent => ({ email, role: 'member', enabled: false, callerId: '', identity: 'x', clients: [], ...more });
const agents = [
  agent('mia@acme.example'),
  agent('raj@acme.example', { enabled: true, callerId: '+919800000000', clients: [{ platform: 'web', registered: true, error: '', lastSeenAt: 1 }, { platform: 'ios', registered: false, error: '', lastSeenAt: 1 }] }),
  agent('lee@acme.example', { enabled: true, clients: [{ platform: 'ios', registered: false, error: 'No microphone', lastSeenAt: 1 }] }),
  agent('kim@acme.example', { enabled: true }),
];
const app = (more: Partial<VobizApp> = {}): VobizApp => ({ id: 'ap1', name: 'main', answerUrl: 'https://x.example/answer', answerMethod: 'POST', hangupUrl: '', fallbackUrl: '', publicUri: false, numbers: ['+919876543210'], ...more });
const numbers: VobizNumber[] = [{ number: '+919876543210', appId: 'ap1', appName: 'main' }, { number: '+919800000001', appId: null, appName: null }];
const vobiz = { id: 'v1', name: 'Voice', provider: 'vobiz', slot: 'voice', isDefault: true, active: true, config: {} };

function routes(more: Record<string, unknown> = {}, connections: unknown[] = [vobiz], canManage = true, manages: string[] = []) {
  const api = mockApi({ [LIST]: { connections, canManage, manages }, [AGENTS]: { agents }, ...more });
  api.set(RUN, (call: { body: unknown }) => {
    const b = call.body as { kind: string };
    if (b.kind === 'vobiz.apps') return { ok: true, data: { apps: [app(), app({ id: 'ap2', name: 'desk', numbers: [] })] } };
    if (b.kind === 'vobiz.numbers') return { ok: true, data: { numbers } };
    return { ok: true, data: {} };
  });
  return api;
}
const kinds = (api: ReturnType<typeof routes>, kind: string) => api.to(RUN).filter((c) => (c.body as { kind: string }).kind === kind);

describe('Calling', () => {
  it('shows who may call and how their apps stand', async () => {
    routes();
    renderPage(<CallingPage title="Calling" />);
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    const table = await screen.findByRole('table', { name: 'People who call' });
    expect(within(table).getByText('Off')).toBeInTheDocument();
    expect(within(table).getByText('Signed in (web)')).toBeInTheDocument();
    expect(within(table).getByText('Problem: No microphone')).toBeInTheDocument();
    expect(within(table).getByText('Not signed in')).toBeInTheDocument();
    expect(within(table).getByText('+919800000000')).toBeInTheDocument();
  });

  it('lets a member call from a number', async () => {
    const api = routes({ [SAVE]: { email: 'mia@acme.example' } });
    renderPage(<CallingPage title="Calling" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Set up mia@acme.example' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByLabelText('Calls show this number')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Set up mia@acme.example' }));
    await userEvent.type(screen.getByLabelText('Calls show this number'), '12');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Write the number with its country code, like +919876543210.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Calls show this number'));
    await userEvent.type(screen.getByLabelText('Calls show this number'), '+919800000002');
    await userEvent.click(screen.getByRole('switch', { name: 'May make and take calls' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(api.to(SAVE)[0]?.body).toEqual({ enabled: true, callerId: '+919800000002' }));
    await vi.waitFor(() => expect(api.to(AGENTS)).toHaveLength(2));
  });

  it('sets up calls from the browser after a yes', async () => {
    const api = routes();
    renderPage(<CallingPage title="Calling" />);
    const setUp = await screen.findByRole('button', { name: 'Set up browser calls' });
    expect(screen.getByText('Not set up')).toBeInTheDocument();
    await userEvent.click(setUp);
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(kinds(api, 'vobiz.browser-setup')).toHaveLength(0);
    api.set(RUN, { status: 400, body: { error: 'Vobiz: wrong token' } });
    await userEvent.click(setUp);
    await userEvent.click(await screen.findByRole('button', { name: 'Set up' }));
    const said = await screen.findByText('Vobiz: wrong token');
    await userEvent.click(await within(said.closest<HTMLElement>('[role="alert"]')!).findByRole('button', { name: 'Close' }));
    expect(screen.queryByText('Vobiz: wrong token')).not.toBeInTheDocument();
    api.set(RUN, { ok: true, data: {} });
    api.set(LIST, { connections: [{ ...vobiz, config: { browser_app: 'ap7' } }], canManage: true, manages: [] });
    await userEvent.click(setUp);
    await userEvent.click(await screen.findByRole('button', { name: 'Set up' }));
    expect(await screen.findByRole('button', { name: 'Set up again' })).toBeInTheDocument();
    expect(kinds(api, 'vobiz.browser-setup').at(-1)!.body).toMatchObject({ args: { confirm: true } });
  });

  it('shows the applications and the numbers, and changes an application', async () => {
    const api = routes();
    renderPage(<CallingPage title="Calling" />);
    expect(await screen.findByText(/https:\/\/x.example\/answer · \+919876543210/)).toBeInTheDocument();
    expect(screen.getByText(/no numbers/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add an application' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Add an application' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Name the application.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/^Name/), 'support');
    await userEvent.type(screen.getByLabelText(/^Answer address/), 'http://x.example/a');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The answer address has to start with https://.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText(/^Answer address/));
    await userEvent.type(screen.getByLabelText(/^Answer address/), 'https://x.example/a');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(kinds(api, 'vobiz.app-save')[0]?.body).toMatchObject({ args: { name: 'support', answerUrl: 'https://x.example/a', id: '', method: 'POST', confirm: true } }));
    await userEvent.click(await screen.findByRole('button', { name: 'Change main' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(kinds(api, 'vobiz.app-save')[1]?.body).toMatchObject({ args: { id: 'ap1', name: 'main' } }));
  });

  it('attaches a number to an application, and takes it away, after a yes', async () => {
    const api = routes();
    renderPage(<CallingPage title="Calling" />);
    await userEvent.click(await screen.findByRole('combobox', { name: 'Answered by +919800000001' }));
    await userEvent.click(screen.getByRole('option', { name: 'desk' }));
    expect(await screen.findByText('Send calls to +919800000001 to desk?')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(kinds(api, 'vobiz.attach')).toHaveLength(0);
    await userEvent.click(await screen.findByRole('combobox', { name: 'Answered by +919800000001' }));
    await userEvent.click(screen.getByRole('option', { name: 'desk' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Attach' }));
    await vi.waitFor(() => expect(kinds(api, 'vobiz.attach')[0]?.body).toEqual({ kind: 'vobiz.attach', args: { number: '+919800000001', appId: 'ap2', confirm: true } }));
    await userEvent.click(await screen.findByRole('combobox', { name: 'Answered by +919876543210' }));
    await userEvent.click(screen.getByRole('option', { name: 'Nothing' }));
    expect(await screen.findByText('Stop answering +919876543210?')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Detach' }));
    await vi.waitFor(() => expect(kinds(api, 'vobiz.detach')[0]?.body).toEqual({ kind: 'vobiz.detach', args: { number: '+919876543210', confirm: true } }));
    // Vobiz refusing is shown, and can be closed.
    api.set(RUN, (call: { body: unknown }) => ((call.body as { kind: string }).kind === 'vobiz.detach' ? { status: 400, body: { error: 'Vobiz: 403' } } : { ok: true, data: { apps: [app()], numbers } }));
    await userEvent.click(await screen.findByRole('combobox', { name: 'Answered by +919876543210' }));
    await userEvent.click(screen.getByRole('option', { name: 'Nothing' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Detach' }));
    const said = await screen.findByText('Vobiz: 403');
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(said.closest<HTMLElement>('.MuiAlert-root')!).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('Vobiz: 403')).not.toBeInTheDocument();
  });

  it('shows empty accounts, and a member only reads', async () => {
    const api = routes({ [LIST]: { connections: [vobiz], canManage: false } });
    api.set(RUN, (call: { body: unknown }) => ((call.body as { kind: string }).kind === 'vobiz.apps' ? { ok: true, data: { apps: [] } } : { ok: true, data: { numbers: [] } }));
    renderPage(<CallingPage title="Calling" />);
    expect(await screen.findByText('No applications yet.')).toBeInTheDocument();
    expect(screen.getByText('This account has no numbers.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add an application' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Set up/ })).not.toBeInTheDocument();
  });

  it('is managed by a member named for Communications', async () => {
    routes({}, [vobiz], false, ['voice']);
    renderPage(<CallingPage title="Calling" />);
    expect(await screen.findByRole('button', { name: 'Set up mia@acme.example' })).toBeInTheDocument();
  });

  it('says what to connect when there is no Vobiz', async () => {
    routes({}, [{ ...vobiz, active: false }]);
    renderPage(<CallingPage title="Calling" />);
    expect(await screen.findByText(/Connect Vobiz under Connections/)).toBeInTheDocument();
  });

  it('shows what went wrong', async () => {
    mockApi({ [LIST]: { status: 500, body: { error: 'Broken.' } } });
    renderPage(<CallingPage title="Calling" />);
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
  });

  it('shows when Vobiz cannot be read', async () => {
    const api = routes();
    api.set(RUN, { status: 400, body: { error: 'Vobiz: 401' } });
    renderPage(<CallingPage title="Calling" />);
    expect(await screen.findByText('Vobiz: 401')).toBeInTheDocument();
  });
});
