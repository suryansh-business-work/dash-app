import { mockApi, record } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CallDrawer, CallList, Calls } from './calls.tsx';
import { API, call, callDetail, FAILED, member, pageOf, show } from './fixtures.ts';

const CALLS = `GET ${API}/calls`;
const features = { [`GET ${API}/m/features`]: pageOf([record({ name: 'Support reply' }, { id: 'f1' })]) };
const pick = async (filter: string, option: string) => {
  await userEvent.click(screen.getByRole('combobox', { name: filter }));
  await userEvent.click(screen.getByRole('option', { name: option }));
};

const text = (file: Blob) => new Promise<string>((resolve) => {
  const reader = new FileReader();
  reader.onload = () => resolve(String(reader.result));
  reader.readAsText(file);
});

describe('the call log', () => {
  it('is for owners and admins', () => {
    const api = mockApi({});
    show(<Calls title="Calls" />, { session: member });
    expect(screen.getByText('Only owners and admins see the call log')).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });

  it('lists the calls with their result, names and cost', async () => {
    mockApi({ ...features, [CALLS]: pageOf([
      call(),
      call({ id: 'u2', status: 'skipped', featureName: null, task: 'crm.summary', channel: 'kiosk', provider: 'acme-ai', priced: false, costUsd: 0 }),
      call({ id: 'u3', status: 'failed' }),
    ]) });
    show(<Calls title="Calls" />);
    const table = await screen.findByRole('table', { name: 'Model calls' });
    expect(await within(table).findByText('Worked')).toBeInTheDocument();
    const stopped = within(table).getByText('crm.summary').closest('tr')!;
    expect(stopped).toHaveTextContent('Stopped');
    expect(stopped).toHaveTextContent('No price');
    expect(stopped).toHaveTextContent('kiosk');
    expect(within(table).getAllByText('$0.02')).toHaveLength(2);
  });

  it('starts from the filters in the address, and sends every filter and the search to the server', async () => {
    const api = mockApi({ ...features, [CALLS]: pageOf([]) });
    show(<Calls title="Calls" />, { query: '?status=failed&feature=gone' });
    expect(await screen.findByText('No calls match.')).toBeInTheDocument();
    const last = () => Object.fromEntries(api.to(CALLS).at(-1)!.query);
    expect(last()).toEqual({ status: 'failed', feature: 'gone', days: '30', sort: 'at', dir: 'desc', page: '0', pageSize: '25' });
    expect(screen.getByRole('combobox', { name: 'AI feature' })).toHaveTextContent('This feature');
    await pick('Result', 'All results');
    await pick('AI feature', 'Support reply');
    await pick('Channel', 'Own AI apps');
    await pick('Provider', 'Anthropic');
    await userEvent.click(screen.getByRole('switch', { name: 'Only calls with no price' }));
    await userEvent.click(screen.getByRole('button', { name: '7 days' }));
    await waitFor(() => expect(last()).toEqual({ feature: 'f1', channel: 'own-ai-app', provider: 'anthropic', unpriced: 'true', days: '7', sort: 'at', dir: 'desc', page: '0', pageSize: '25' }));
    await userEvent.click(screen.getByRole('switch', { name: 'Only calls with no price' }));
    await userEvent.type(screen.getByPlaceholderText('Task, model, person, app or error'), 'timeout');
    await waitFor(() => expect(last()).toMatchObject({ q: 'timeout' }));
    expect(last()).not.toHaveProperty('unpriced');
  });

  it('sorts on the server', async () => {
    const api = mockApi({ ...features, [CALLS]: pageOf([call()]) });
    show(<Calls title="Calls" />);
    const cost = within(await screen.findByRole('table', { name: 'Model calls' })).getByRole('button', { name: /^Cost/ });
    await userEvent.click(cost);
    await waitFor(() => expect(api.to(CALLS).at(-1)!.query.get('sort')).toBe('cost'));
  });

  it('exports the calls with the words people read', async () => {
    const files: Blob[] = [];
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (file: Blob) => { files.push(file); return 'blob:x'; }, revokeObjectURL: () => {} }));
    mockApi({ ...features, [CALLS]: pageOf([call(), call({ id: 'u2', provider: 'acme-ai' })]) });
    show(<Calls title="Calls" />);
    await screen.findAllByText('Worked');
    await userEvent.click(screen.getByRole('button', { name: 'Columns' }));
    await userEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Provider' }));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'CSV: this page (2)' }));
    await waitFor(() => expect(files).toHaveLength(1));
    const lines = (await text(files[0]!)).split('\r\n');
    expect(lines[1]).toContain('Worked');
    expect(lines[1]).toContain('0.02,900,OpenAI');
    expect(lines[2]).toContain('acme-ai');
  });

  it('opens a call from the log', async () => {
    mockApi({ ...features, [CALLS]: pageOf([call()]), [`GET ${API}/calls/u1`]: callDetail() });
    show(<Calls title="Calls" />);
    await userEvent.click(await screen.findByText('Worked'));
    expect(await within(screen.getByRole('dialog')).findByText('iPhone')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('one call', () => {
  const open = (detail: unknown) => {
    mockApi({ [`GET ${API}/calls/u1`]: detail });
    show(<CallDrawer id="u1" onClose={() => {}} />);
  };

  it('shows the prompt and the answer when they are kept', async () => {
    open(callDetail({ system: 'You answer tickets.', request: 'Where is my order?', answer: 'On its way.', reported: true }));
    expect(await screen.findByText('You answer tickets.')).toBeInTheDocument();
    expect(screen.getByText('On its way.')).toBeInTheDocument();
    expect(screen.getByText('Reported by the app')).toBeInTheDocument();
    expect(screen.queryByText(/were not kept/)).not.toBeInTheDocument();
  });

  it('says why a call was stopped, how to keep the texts, and shows unknown names as they are', async () => {
    open(callDetail({ status: 'skipped', error: 'The allowance is used up.', provider: 'acme-ai', channel: 'kiosk' }));
    expect(await screen.findByText('The allowance is used up.')).toBeInTheDocument();
    expect(screen.getByText(/were not kept/)).toBeInTheDocument();
    expect(screen.getByText('acme-ai')).toBeInTheDocument();
    expect(screen.getByText('kiosk')).toBeInTheDocument();
  });

  it('says when it cannot be loaded', async () => {
    open(FAILED);
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

describe('a short list of calls', () => {
  it('shows a dash for what is not known', () => {
    show(<CallList label="Latest" rows={[call({ model: '', person: '' })]} />);
    expect(within(screen.getByRole('table', { name: 'Latest' })).getAllByText('—')).toHaveLength(2);
  });
});
