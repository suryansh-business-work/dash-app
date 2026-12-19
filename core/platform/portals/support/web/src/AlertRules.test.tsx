import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { AlertRules } from './AlertRules.tsx';
import { agent, API, definition, M, page, rows, stubEvents, T } from './fixtures.ts';

const rule = record({ name: 'New tickets', event: 'ticket-created', channel: 'slack', destination: '#support', active: true }, { id: 'r1', version: 4 });
const off = record({ name: 'Old phone', event: 'gone', channel: 'pager', destination: '12', active: false }, { id: 'r2' });
const LIST = T('alert-rules');
const ON = `GET ${M('alert-rules')}`;
const RESULTS = `GET ${API}/alert-rules/results`;
const TEST = `POST ${API}/alert-rules/r1/test`;
const DELETE = `DELETE ${M('alert-rules')}/r1`;
const failed = { status: 'failed', error: 'channel_not_found', at: '2026-12-10T10:00:00Z' };
const show = () => renderPage(<AlertRules title="Alert rules" />, { session: agent, definition });
const line = (name: string) => within(screen.getByRole('row', { name: new RegExp(name) }));

describe('Alert rules', () => {
  it('shows each rule with how its last alert went, and warns about the broken ones', async () => {
    mockApi({ [LIST]: rows([rule, off]), [ON]: page([rule]), [RESULTS]: { items: { r1: failed, r2: failed } } });
    show();
    expect(await screen.findByText('The last alert did not go out for: New tickets. Check where it goes, then send a test.')).toBeInTheDocument();
    expect(line('New tickets').getByText('Failed')).toBeInTheDocument();
    expect(line('New tickets').getByText(/ · channel_not_found$/)).toBeInTheDocument();
    expect(line('New tickets').getByText('Slack channel')).toBeInTheDocument();
    expect(line('Old phone').getByText('Off')).toBeInTheDocument();
  });

  it('sends a test, and shows its result when it comes', async () => {
    const send = stubEvents();
    const api = mockApi({ [LIST]: rows([rule]), [RESULTS]: { items: {} }, [TEST]: { message: record({}) } });
    show();
    expect(await screen.findByText('None yet')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Test' }));
    expect(await screen.findByText('A test is on its way to #support.')).toBeInTheDocument();
    api.set(RESULTS, { items: { r1: { status: 'sent', error: null, at: '2026-12-10T10:00:00Z' } } });
    send('record', { module: 'outbox', id: 'o1', action: 'updated' });
    expect(await screen.findByText('Sent')).toBeInTheDocument();
    api.set(TEST, { status: 422, body: { error: 'This rule is off' } });
    await userEvent.click(screen.getByRole('button', { name: 'Test' }));
    expect(await screen.findByText('This rule is off')).toBeInTheDocument();
  });

  it('adds a rule, with help for where it goes', async () => {
    const ADD = `POST ${M('alert-rules')}`;
    const api = mockApi({ [LIST]: rows([]), [RESULTS]: { items: {} }, [ADD]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { destination: 'Use a channel like #support' } } } });
    show();
    expect(await screen.findByText(/No alert rules yet/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New rule' }));
    const dialog = within(screen.getByRole('dialog', { name: 'New alert rule' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Name this rule')).toBeInTheDocument();
    expect(dialog.getByText('Choose when it alerts')).toBeInTheDocument();
    expect(dialog.getByText('Say where it goes')).toBeInTheDocument();
    fireEvent.change(dialog.getByLabelText('Name'), { target: { value: 'Urgent by email' } });
    await userEvent.click(dialog.getByLabelText('When'));
    await userEvent.click((await screen.findAllByRole('option'))[0]!);
    fireEvent.change(dialog.getByLabelText('Slack channel'), { target: { value: '#x' } });
    await userEvent.click(dialog.getByLabelText('Send by'));
    await userEvent.click(await screen.findByRole('option', { name: 'Email' }));
    expect(dialog.getByLabelText('Email address')).toHaveValue('');
    fireEvent.change(dialog.getByLabelText('Email address'), { target: { value: 'team@acme.com' } });
    await userEvent.click(dialog.getByLabelText('On'));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Use a channel like #support')).toBeInTheDocument();
    api.set(ADD, rule);
    api.set(LIST, rows([rule]));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('New tickets')).toBeInTheDocument();
    expect(api.to(ADD).at(-1)?.body).toEqual({ values: { name: 'Urgent by email', event: expect.any(String), channel: 'email', destination: 'team@acme.com', active: false } });
  });

  it('changes a rule at the version it was read, or closes on Cancel', async () => {
    const SAVE = `PUT ${M('alert-rules')}/r1`;
    const api = mockApi({ [LIST]: rows([rule]), [RESULTS]: { items: {} }, [SAVE]: rule });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Edit alert rule' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    fireEvent.change(screen.getByLabelText('Slack channel'), { target: { value: '#help' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(SAVE)[0]?.body).toMatchObject({ values: { destination: '#help', channel: 'slack' }, version: 4 });
  });

  it('deletes a rule once it is sure', async () => {
    const api = mockApi({ [LIST]: rows([rule]), [RESULTS]: { items: {} }, [DELETE]: { status: 409, body: { error: 'This rule was changed by someone else' } } });
    show();
    const answer = async (button: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
      const ask = within(await screen.findByRole('dialog', { name: 'Delete “New tickets”?' }));
      await userEvent.click(ask.getByRole('button', { name: button }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await answer('Cancel');
    expect(api.to(DELETE)).toHaveLength(0);
    await answer('Delete');
    expect(await screen.findByText('This rule was changed by someone else')).toBeInTheDocument();
    api.set(DELETE, { status: 204 });
    api.set(LIST, rows([]));
    await answer('Delete');
    expect(await screen.findByText(/No alert rules yet/)).toBeInTheDocument();
    expect(api.to(DELETE)[0]?.query.get('version')).toBe('4');
  });

  it('opens on what the link asks for, and exports how the last alerts went', async () => {
    const files: Blob[] = [];
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (b: Blob) => { files.push(b); return 'blob:x'; }, revokeObjectURL: vi.fn() }));
    const api = mockApi({ [LIST]: rows([rule, off]), [RESULTS]: { items: { r1: failed } } });
    renderPage(<AlertRules title="Alert rules" />, { session: agent, definition, path: '/?f.channel=slack' });
    expect(await screen.findByText('Failed')).toBeInTheDocument();
    expect(JSON.stringify(api.to(LIST)[0]?.body)).toContain('"slack"');
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'CSV: this page (2)' }));
    await waitFor(() => expect(files).toHaveLength(1));
    const text = await files[0]!.text();
    expect(text).toContain('channel_not_found');
    expect(text).toContain('None yet');
  });

  it('shows when the rules cannot be loaded', async () => {
    mockApi({ [LIST]: { status: 500, body: { error: 'Rules are down' } }, [RESULTS]: { items: {} } });
    show();
    expect(await screen.findByText('Rules are down')).toBeInTheDocument();
  });
});
