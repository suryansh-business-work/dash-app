import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { OutsideList, OutsideSource } from './api.ts';
import { API, AT, definition, toasts } from './fixtures.ts';
import { Outside } from './Outside.tsx';

const LIST = `GET ${API}/outside`;
const kinds: OutsideList['kinds'] = [
  { id: 'gmail', label: 'Gmail', hint: 'Mail found by words.' },
  { id: 'slack', label: 'Slack channel', hint: 'One public channel.' },
  { id: 'github-issues', label: 'GitHub issues', hint: 'Issues of one repository.' },
  { id: 'github-readme', label: 'GitHub README', hint: 'One README.' },
  { id: 'mcp', label: 'MCP server tool', hint: 'One reading tool.' },
];
const source = (id: string, more: Partial<OutsideSource> = {}): OutsideSource => ({
  id, kind: 'gmail', name: `Source ${id}`, connection: '', target: 'label:inbox', arguments: '', everyHours: 24, shared: 'admins', on: true, status: 'done',
  error: '', startedAt: AT, doneAt: AT, count: 12, runs: [{ at: AT, count: 12, error: '', seconds: 3 }, { at: AT - 1, count: 0, error: 'Gmail said no.', seconds: 1 }], createdBy: 'asha@acme.com', ...more,
});
const list = (sources: OutsideSource[], events = true): OutsideList => ({ sources, kinds, events });
const show = () => renderPage(<Outside title="Outside sources" />, { definition, session: sessionAs('intel', 'admin'), path: '/o/acme/outside' });
const card = async (name: string) => within((await screen.findByRole('heading', { name })).closest<HTMLElement>('.MuiPaper-root')!);

describe('Outside sources', () => {
  it('shows each source, how it stands and how the last readings went', async () => {
    mockApi({
      [LIST]: list([
        source('a'),
        source('b', { kind: 'slack', target: 'C0123456789', status: 'failed', error: 'No channel.', shared: 'everyone', doneAt: 0, runs: [] }),
        source('c', { on: false, status: 'idle', everyHours: 0 }),
        source('d', { everyHours: 5 }),
      ]),
    });
    show();
    const a = await card('Source a');
    expect(a.getByText('Up to date')).toBeInTheDocument();
    expect(a.getByText('Owners and admins find it')).toBeInTheDocument();
    expect(a.getByText(/Every day\. Last read .*12 records/)).toBeInTheDocument();
    expect(a.getByText(/failed \(Gmail said no\.\)/)).toBeInTheDocument();
    expect(a.getByText(/12 records in 3 s/)).toBeInTheDocument();
    const b = await card('Source b');
    expect(b.getByText('Failed')).toBeInTheDocument();
    expect(b.getByText('No channel.')).toBeInTheDocument();
    expect(b.getByText('Everyone finds it')).toBeInTheDocument();
    expect(b.getByText(/Not read yet\./)).toBeInTheDocument();
    const c = await card('Source c');
    expect(c.getByText('Switched off')).toBeInTheDocument();
    expect(c.getByRole('button', { name: 'Read now' })).toBeDisabled();
    expect(c.getByText(/Only when I ask/)).toBeInTheDocument();
    expect((await card('Source d')).getByText(/Only when I ask/)).toBeInTheDocument();
  });

  it('says what to do first, and that events are off', async () => {
    mockApi({ [LIST]: list([], false) });
    show();
    expect(await screen.findByText(/Nothing outside is read yet/)).toBeInTheDocument();
    expect(screen.getByText(/runs without events/)).toBeInTheDocument();
  });

  it('shows what went wrong', async () => {
    mockApi({ [LIST]: { status: 403, body: { error: 'Only owners and admins of the organization can do this.' } } });
    show();
    expect(await screen.findByText('Only owners and admins of the organization can do this.')).toBeInTheDocument();
  });

  it('adds a source of each kind, with what each kind needs', async () => {
    const calls = mockApi({
      [LIST]: list([]),
      [`POST ${API}/outside`]: source('n'),
      [`GET ${API}/outside/channels`]: { channels: [{ id: 'C0123456789', name: 'general' }], team: 'Acme' },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Add a source' }));
    const dialog = await screen.findByRole('dialog', { name: 'Add an outside source' });
    let ui = within(dialog);
    await userEvent.click(ui.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Add a source' }));
    ui = within(await screen.findByRole('dialog', { name: 'Add an outside source' }));
    await userEvent.click(ui.getByRole('button', { name: 'Save' }));
    expect(await ui.findByText('Give it a name of at least 2 characters.')).toBeInTheDocument();
    expect(ui.getByText('Write the words to search for.')).toBeInTheDocument();
    await userEvent.type(ui.getByRole('textbox', { name: 'Name' }), 'Inbox');
    await userEvent.type(ui.getByRole('textbox', { name: 'Words to search for' }), 'label:inbox');
    await userEvent.click(ui.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(calls.to(`POST ${API}/outside`)[0]?.body).toEqual({
      kind: 'gmail', name: 'Inbox', connection: '', target: 'label:inbox', arguments: '', everyHours: 24, shared: 'admins',
    }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const pick = async (kind: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Add a source' }));
      const d = within(await screen.findByRole('dialog', { name: 'Add an outside source' }));
      await userEvent.click(d.getByRole('combobox', { name: 'What to read' }));
      await userEvent.click(await screen.findByRole('option', { name: kind }));
      return d;
    };
    // Slack: the channel is chosen from the workspace.
    let d = await pick('Slack channel');
    await userEvent.type(d.getByRole('textbox', { name: 'Name' }), 'General');
    await userEvent.click(d.getByRole('combobox', { name: 'Channel' }));
    await userEvent.click(await screen.findByRole('option', { name: '#general' }));
    await userEvent.click(d.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(calls.to(`POST ${API}/outside`)[1]?.body).toMatchObject({ kind: 'slack', target: 'C0123456789' }));
    // GitHub: a repository, written like owner/name.
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    d = await pick('GitHub issues');
    await userEvent.type(d.getByRole('textbox', { name: 'Name' }), 'Platform');
    await userEvent.type(d.getByRole('textbox', { name: 'Repository' }), 'platform');
    await userEvent.click(d.getByRole('button', { name: 'Save' }));
    expect(await d.findByText('Write the repository like dashapp-cloud/platform.')).toBeInTheDocument();
    await userEvent.type(d.getByRole('textbox', { name: 'Repository' }), '{Control>}a{/Control}dashapp-cloud/platform');
    await userEvent.click(d.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(calls.to(`POST ${API}/outside`)[2]?.body).toMatchObject({ kind: 'github-issues', target: 'dashapp-cloud/platform' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    // An MCP tool with its arguments as a JSON object.
    d = await pick('MCP server tool');
    await userEvent.type(d.getByRole('textbox', { name: 'Name' }), 'Leads');
    await userEvent.type(d.getByRole('textbox', { name: 'Tool' }), 'list_leads');
    await userEvent.click(d.getByRole('button', { name: 'More options' }));
    await userEvent.click(d.getByRole('textbox', { name: 'Arguments' }));
    await userEvent.paste('[1]');
    await userEvent.click(d.getByRole('button', { name: 'Save' }));
    expect(await d.findByText(/Write the arguments as a JSON object/)).toBeInTheDocument();
    await userEvent.clear(d.getByRole('textbox', { name: 'Arguments' }));
    await userEvent.type(d.getByRole('textbox', { name: 'Arguments' }), 'not json');
    await userEvent.click(d.getByRole('button', { name: 'Save' }));
    expect(await d.findByText(/Write the arguments as a JSON object/)).toBeInTheDocument();
    await userEvent.clear(d.getByRole('textbox', { name: 'Arguments' }));
    await userEvent.click(d.getByRole('textbox', { name: 'Arguments' }));
    await userEvent.paste('{"limit": 5}');
    await userEvent.click(d.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(calls.to(`POST ${API}/outside`)[3]?.body).toMatchObject({ kind: 'mcp', target: 'list_leads', arguments: '{"limit": 5}' }));
  }, 60_000);

  it('says when the channels cannot be read, and keeps the chosen one', async () => {
    mockApi({
      [LIST]: list([source('s', { kind: 'slack', target: 'C0999999999', connection: 'sl1' })]),
      [`GET ${API}/outside/channels`]: { status: 502, body: { error: 'Slack said no.' } },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Change Source s' }));
    const dialog = await screen.findByRole('dialog', { name: 'Change the source' });
    expect(await within(dialog).findByText('Slack said no.')).toBeInTheDocument();
    expect(within(dialog).getByRole('combobox', { name: 'Channel' })).toHaveTextContent('C0999999999');
    // What it reads cannot change.
    expect(within(dialog).getByRole('combobox', { name: 'What to read' })).toHaveAttribute('aria-disabled', 'true');
  });

  it('changes a source, reads it now, switches it and deletes it', async () => {
    const said = toasts();
    const calls = mockApi({
      [LIST]: list([source('a'), source('b', { kind: 'mcp', target: 'list_leads', arguments: '{"limit": 5}', status: 'idle', doneAt: 0, runs: [] })]),
      [`PUT ${API}/outside/a`]: source('a', { name: 'Renamed' }),
      [`POST ${API}/outside/a/sync`]: source('a', { status: 'waiting' }),
      [`PUT ${API}/outside/a/switch`]: source('a', { on: false }),
      [`DELETE ${API}/outside/a`]: { id: 'a', removed: 3 },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Change Source a' }));
    const dialog = await screen.findByRole('dialog', { name: 'Change the source' });
    await userEvent.clear(within(dialog).getByRole('textbox', { name: 'Name' }));
    await userEvent.type(within(dialog).getByRole('textbox', { name: 'Name' }), 'Renamed');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(calls.to(`PUT ${API}/outside/a`)[0]?.body).toMatchObject({ name: 'Renamed', kind: 'gmail', everyHours: 24 }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const a = await card('Source a');
    await userEvent.click(a.getByRole('button', { name: 'Read now' }));
    await waitFor(() => expect(said).toContain('Source a is being read.'));
    expect(calls.to(`POST ${API}/outside/a/sync`)).toHaveLength(1);
    await userEvent.click(a.getByRole('switch', { name: 'Source a is read' }));
    await waitFor(() => expect(calls.to(`PUT ${API}/outside/a/switch`)[0]?.body).toEqual({ on: false }));
    await userEvent.click(a.getByRole('button', { name: 'Delete Source a' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(calls.to(`DELETE ${API}/outside/a`)).toHaveLength(0);
    await userEvent.click(a.getByRole('button', { name: 'Delete Source a' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(calls.to(`DELETE ${API}/outside/a`)).toHaveLength(1));
    expect(said).toContain('Source a was deleted.');
  }, 30_000);

  it('shows the progress of a reading and looks again until it is done', async () => {
    let n = 0;
    const calls = mockApi({ [LIST]: list([]) });
    calls.set(LIST, () => list([source('a', { status: n++ === 0 ? 'syncing' : 'done' })]));
    show();
    const a = await card('Source a');
    expect(a.getByLabelText('Source a is being read')).toBeInTheDocument();
    expect(a.getByRole('button', { name: 'Read now' })).toBeDisabled();
    await waitFor(() => expect(screen.queryByLabelText('Source a is being read')).not.toBeInTheDocument(), { timeout: 6_000 });
    expect(calls.to(LIST).length).toBeGreaterThan(1);
  }, 15_000);

  it('says when a change is refused', async () => {
    const said = toasts();
    mockApi({
      [LIST]: list([source('a')]),
      [`POST ${API}/outside/a/sync`]: { status: 429, body: { error: 'It was read a moment ago. Wait half a minute.' } },
    });
    show();
    await userEvent.click((await card('Source a')).getByRole('button', { name: 'Read now' }));
    await waitFor(() => expect(said).toContain('It was read a moment ago. Wait half a minute.'));
  });
});
