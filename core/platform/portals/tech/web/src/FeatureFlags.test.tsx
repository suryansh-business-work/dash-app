import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import type { FlagRow } from './api.ts';
import { FeatureFlags, found, ordered } from './FeatureFlags.tsx';
import { options, TECH } from './fixtures.ts';

const row = (values: Record<string, unknown>, id: string, extra: Partial<FlagRow> = {}): FlagRow => ({
  ...record(values, { id }),
  effective: values.enabled === true,
  groupKey: null,
  children: 0,
  ...extra,
});
const group = row({ key: 'checkout', name: 'Checkout', enabled: false, rolloutPercent: 100 }, 'g1', { children: 1 });
const child = row({ key: 'new-cart', name: 'New cart', enabled: true, group: 'g1', rolloutPercent: 25, environments: ['staging'] }, 'c1', { effective: false, groupKey: 'checkout' });
const loose = row({ key: 'dark-mode', name: 'Dark mode', enabled: true }, 'l1');
const page = () => renderPage(<FeatureFlags title="Feature flags" />, options());

describe('Feature flags', () => {
  it('orders groups before the flags inside them', () => {
    expect(ordered([child, loose, group]).map((o) => [o.flag.id, o.depth])).toEqual([['g1', 0], ['c1', 1], ['l1', 0]]);
  });

  it('finds flags by words and state, and keeps their group', async () => {
    expect(found([group, child, loose], 'cart', '').map((f) => f.id)).toEqual(['g1', 'c1']);
    expect(found([group, child, loose], '', 'live').map((f) => f.id)).toEqual(['l1']);
    expect(found([group, child, loose], '', 'off').map((f) => f.id)).toEqual(['g1', 'c1']);
    mockApi({ [`GET ${TECH}/flags`]: { items: [group, child, { ...loose, values: { ...loose.values, protected: true } }] } });
    page();
    expect(await screen.findByText('Protected')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Search flags'), 'dark');
    expect(screen.queryByText('new-cart')).not.toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('State'));
    await userEvent.click(await screen.findByRole('option', { name: 'Off' }));
    expect(screen.getByText('No flag fits.')).toBeInTheDocument();
  });

  it('shows a flag under an off group as off', async () => {
    mockApi({ [`GET ${TECH}/flags`]: { items: [group, child, loose] } });
    page();
    const table = await screen.findByRole('table', { name: 'Feature flags' });
    const cart = within(table).getByText('new-cart').closest('tr')!;
    expect(within(cart).getByText('Group off')).toBeInTheDocument();
    expect(within(cart).getByText('25%')).toBeInTheDocument();
    expect(within(cart).getByText('Staging')).toBeInTheDocument();
    expect(within(table).getByText('Group of 1')).toBeInTheDocument();
  });

  it('switches a flag with its version', async () => {
    const api = mockApi({ [`GET ${TECH}/flags`]: { items: [loose] }, [`POST ${TECH}/flags/l1/toggle`]: { flag: loose } });
    page();
    await userEvent.click(await screen.findByRole('switch', { name: 'Switch dark-mode' }));
    expect(api.to(`POST ${TECH}/flags/l1/toggle`)[0]?.body).toEqual({ enabled: false, version: 1 });
  });

  it('checks the key and the emails before creating', async () => {
    const api = mockApi({ [`GET ${TECH}/flags`]: { items: [group] }, [`POST ${TECH}/flags`]: { status: 201, body: { flag: loose } } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'New flag' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Key'), 'Bad Key');
    await userEvent.type(within(dialog).getByLabelText('Always on for'), 'not-an-email');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await within(dialog).findByText('Key may contain lowercase letters, digits, dashes and underscores')).toBeInTheDocument();
    expect(within(dialog).getByText('Name is required')).toBeInTheDocument();
    expect(within(dialog).getByText('"not-an-email" is not an email address.')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/flags`)).toHaveLength(0);

    await userEvent.clear(within(dialog).getByLabelText('Key'));
    await userEvent.type(within(dialog).getByLabelText('Key'), 'dark-mode');
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Dark mode');
    await userEvent.clear(within(dialog).getByLabelText('Always on for'));
    await userEvent.type(within(dialog).getByLabelText('Always on for domains'), 'acme.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    await screen.findByRole('button', { name: 'New flag' });
    expect(api.to(`POST ${TECH}/flags`)[0]?.body).toMatchObject({ key: 'dark-mode', name: 'Dark mode', includeDomains: ['acme.com'], rolloutPercent: 100, group: null });
  });

  it('says what one person gets', async () => {
    mockApi({
      [`GET ${TECH}/flags`]: { items: [loose] },
      [`POST ${TECH}/flags/evaluate`]: { decisions: [{ key: 'dark-mode', name: 'Dark mode', on: true, reason: 'On for everyone.' }] },
    });
    page();
    await userEvent.type(await screen.findByLabelText('Email'), 'bad');
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(await screen.findByText('Enter an email address like name@example.com.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Email'));
    await userEvent.type(screen.getByLabelText('Email'), 'ana@example.com');
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(await screen.findByText('On for everyone.')).toBeInTheDocument();
  });
});

describe('Feature flags: every state', () => {
  const FLAGS = `GET ${TECH}/flags`;

  it('shows a failed load, and says when there are no flags', async () => {
    mockApi({ [FLAGS]: { status: 500, body: { error: 'Flags are unavailable.' } } });
    const { unmount } = page();
    expect(await screen.findByText('Flags are unavailable.')).toBeInTheDocument();
    unmount();
    mockApi({ [FLAGS]: { items: [] } });
    page();
    expect(await screen.findByText('No feature flags yet.')).toBeInTheDocument();
  });

  it('keeps a flag whose group is gone, at the end', () => {
    const orphan = row({ key: 'lost', group: 'gone' }, 'o1');
    expect(ordered([orphan, loose]).map((o) => [o.flag.id, o.depth])).toEqual([['l1', 0], ['o1', 1]]);
  });

  it('shows plain off flags, every environment, and environments it does not know', async () => {
    const off = row({ key: 'beta', name: 'Beta', enabled: false, environments: 'qa, production' }, 'b1');
    const bare = row({ key: 'bare', name: 'Bare', enabled: true }, 'b2', { effective: true });
    mockApi({ [FLAGS]: { items: [off, bare] } });
    page();
    const table = await screen.findByRole('table', { name: 'Feature flags' });
    const beta = within(table).getByText('beta').closest('tr')!;
    expect(within(beta).getByText('Off')).toBeInTheDocument();
    expect(within(beta).getByText('qa, Production')).toBeInTheDocument();
    const b2 = within(table).getByText('bare').closest('tr')!;
    expect(within(b2).getByText('100%')).toBeInTheDocument();
    expect(within(b2).getByText('All')).toBeInTheDocument();
    expect(within(b2).getByText('Live')).toBeInTheDocument();
  });

  it('shows a failed switch, deletes a flag and shows a failed delete', async () => {
    const api = mockApi({
      [FLAGS]: { items: [loose] },
      [`POST ${TECH}/flags/l1/toggle`]: { status: 409, body: { error: 'Someone else changed this flag.' } },
      [`DELETE ${TECH}/flags/l1`]: { status: 204 },
    });
    page();
    await userEvent.click(await screen.findByRole('switch', { name: 'Switch dark-mode' }));
    expect(await screen.findByText('Someone else changed this flag.')).toBeInTheDocument();
    const answer = async (button: string) => {
      await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete dark-mode?' })).getByRole('button', { name: button }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await answer('Cancel');
    expect(api.to(`DELETE ${TECH}/flags/l1`)).toHaveLength(0);
    await answer('Delete');
    expect(await screen.findByText('Deleted dark-mode.')).toBeInTheDocument();
    expect(api.to(`DELETE ${TECH}/flags/l1`)).toHaveLength(1);
    api.set(`DELETE ${TECH}/flags/l1`, { status: 404, body: { error: 'That flag is gone.' } });
    await answer('Delete');
    expect(await screen.findByText('That flag is gone.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('That flag is gone.')).not.toBeInTheDocument();
  }, 20_000);

  it('exports the flags as a JSON file, and shows a failed export', async () => {
    const createObjectURL = vi.fn(() => 'blob:flags');
    const revokeObjectURL = vi.fn();
    Object.assign(URL, { createObjectURL, revokeObjectURL });
    onTestFinished(() => {
      Reflect.deleteProperty(URL, 'createObjectURL');
      Reflect.deleteProperty(URL, 'revokeObjectURL');
    });
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
    const api = mockApi({ [FLAGS]: { items: [loose] }, [`GET ${TECH}/flags/export`]: { flags: [] } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Export' }));
    await waitFor(() => expect(click).toHaveBeenCalledOnce());
    expect((click.mock.contexts[0] as HTMLAnchorElement).download).toBe('feature-flags-acme.json');
    expect(revokeObjectURL).toHaveBeenCalledWith('blob:flags');
    api.set(`GET ${TECH}/flags/export`, { status: 403, body: { error: 'Only owners export flags.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    expect(await screen.findByText('Only owners export flags.')).toBeInTheDocument();
  });

  it('shows what a file changes, imports it, and says what was not grouped, what is not JSON, and what the server refused', async () => {
    const plan = [
      { key: 'a', name: 'A', does: 'create', changes: [] },
      { key: 'b', name: 'B', does: 'update', changes: ['enabled', 'rolloutPercent'] },
    ];
    const answers = (done: object, rows: object[] = plan) => (call: { query: URLSearchParams }) => (call.query.get('preview') ? { plan: rows } : done);
    const api = mockApi({ [FLAGS]: { items: [loose] }, [`POST ${TECH}/flags/import`]: answers({ created: 1, updated: 2, skipped: ['a', 'b'] }) });
    const accept = async () => {
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Import these flags?' })).getByRole('button', { name: 'Import' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    page();
    const input = await screen.findByLabelText('Import file');
    fireEvent.change(input, { target: { files: [] } });
    expect(api.to(`POST ${TECH}/flags/import`)).toHaveLength(0);
    fireEvent.change(input, { target: { files: [new File(['{"flags":[]}'], 'flags.json', { type: 'application/json' })] } });
    expect(await screen.findByText('On or off, Rollout')).toBeInTheDocument();
    await accept();
    expect(await screen.findByText('Imported: 1 new, 2 updated. Not grouped: a b')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/flags/import`).map((c) => [c.query.get('preview'), c.body])).toEqual([['true', { flags: [] }], [null, { flags: [] }]]);
    api.set(`POST ${TECH}/flags/import`, answers({ created: 0, updated: 0, skipped: [] }));
    fireEvent.change(input, { target: { files: [new File(['{}'], 'flags.json')] } });
    await accept();
    expect(await screen.findByText('Imported: 0 new, 0 updated.')).toBeInTheDocument();
    api.set(`POST ${TECH}/flags/import`, answers({}, [{ key: 'a', name: 'A', does: 'nothing', changes: [] }]));
    fireEvent.change(input, { target: { files: [new File(['{}'], 'flags.json')] } });
    const same = await screen.findByRole('dialog', { name: 'Import these flags?' });
    expect(within(same).getByRole('button', { name: 'Import' })).toBeDisabled();
    await userEvent.click(within(same).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    fireEvent.change(input, { target: { files: [new File(['not json'], 'flags.json')] } });
    expect(await screen.findByText('That file is not JSON.')).toBeInTheDocument();
    api.set(`POST ${TECH}/flags/import`, { status: 400, body: { error: 'Unknown file version.' } });
    fireEvent.change(input, { target: { files: [new File(['{}'], 'flags.json')] } });
    expect(await screen.findByText('Unknown file version.')).toBeInTheDocument();
  }, 20_000);

  it('edits a flag with its version, in a group, with targeting', async () => {
    const full = row({
      key: 'new-cart', name: 'New cart', description: 'Cart v2', enabled: true, group: 'g1', rolloutPercent: 25, environments: ['staging'],
      includeEmails: 'ana@acme.com', includeDomains: ['acme.com'], excludeEmails: '', owner: 'olga@acme.com', removeBy: '2027-01-31',
    }, 'c1');
    const api = mockApi({ [FLAGS]: { items: [group, full, loose] }, [`PUT ${TECH}/flags/c1`]: { flag: full } });
    page();
    const table = await screen.findByRole('table', { name: 'Feature flags' });
    await userEvent.click(within(within(table).getByText('new-cart').closest('tr')!).getByRole('button', { name: 'Edit' }));
    let dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Edit new-cart')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Key')).toBeDisabled();
    expect(within(dialog).getByText('A flag’s key cannot change.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(within(table).getByText('new-cart').closest('tr')!).getByRole('button', { name: 'Edit' }));
    dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Who gets it' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Description and ownership' }));

    await userEvent.click(within(dialog).getByLabelText('Group'));
    const listbox = await screen.findByRole('listbox');
    expect(within(listbox).queryByRole('option', { name: /New cart/ })).not.toBeInTheDocument();
    await userEvent.click(within(listbox).getByRole('option', { name: 'No group' }));
    await userEvent.click(within(dialog).getByLabelText('Group'));
    await userEvent.click(await screen.findByRole('option', { name: 'Dark mode (dark-mode)' }));

    fireEvent.change(within(dialog).getByLabelText('Rollout %'), { target: { value: '' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Use a share from 0 to 100.')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Rollout %'), { target: { value: '50' } });

    await userEvent.click(within(dialog).getByLabelText('Environments'));
    await userEvent.click(await screen.findByRole('option', { name: 'Production' }));
    await userEvent.keyboard('{Escape}');
    await userEvent.click(within(dialog).getByRole('switch', { name: 'On' }));
    fireEvent.change(within(dialog).getByLabelText('Description'), { target: { value: 'Cart v3' } });
    fireEvent.change(within(dialog).getByLabelText('Always off for'), { target: { value: 'bob@acme.com' } });
    await userEvent.click(within(dialog).getByRole('switch', { name: /^Protected/ }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${TECH}/flags/c1`)).toHaveLength(1));
    expect(api.to(`PUT ${TECH}/flags/c1`)[0]?.body).toEqual({
      name: 'New cart', description: 'Cart v3', enabled: false, group: 'l1', rolloutPercent: 50, environments: ['staging', 'production'],
      includeEmails: 'ana@acme.com', includeDomains: ['acme.com'], excludeEmails: 'bob@acme.com', owner: 'olga@acme.com', removeBy: '2027-01-31', protected: true, version: 1,
    });
  });

  it('takes environments typed into the hidden field, and shows owner, date and domain problems', async () => {
    const api = mockApi({ [FLAGS]: { items: [] }, [`POST ${TECH}/flags`]: { status: 422, body: { error: 'Check the flag.', fields: { includeDomains: 'That domain is not yours.' } } } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'New flag' }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Key'), { target: { value: 'beta' } });
    fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'Beta' } });
    fireEvent.change(within(dialog).getByLabelText('Owner'), { target: { value: 'olga' } });
    fireEvent.change(within(dialog).getByLabelText('Remove by'), { target: { value: '2027-02-01' } });
    fireEvent.change(within(dialog).getByLabelText('Always on for domains'), { target: { value: 'acme.com, nodot' } });
    const native = within(dialog).getByLabelText('Environments').parentElement!.querySelector('input')!;
    fireEvent.change(native, { target: { value: 'staging' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await within(dialog).findByText('Enter an email address.')).toBeInTheDocument();
    expect(within(dialog).getByText('Use email domains such as example.com.')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Environments').parentElement).toHaveTextContent('Staging');

    fireEvent.change(within(dialog).getByLabelText('Owner'), { target: { value: 'olga@acme.com' } });
    fireEvent.change(within(dialog).getByLabelText('Always on for domains'), { target: { value: 'acme.com' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await within(dialog).findByText('That domain is not yours.')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/flags`)[0]?.body).toMatchObject({ key: 'beta', environments: ['staging'], owner: 'olga@acme.com', removeBy: '2027-02-01' });
  });

  it('checks a person in one environment, and shows off flags, no flags and a failed check', async () => {
    const api = mockApi({
      [FLAGS]: { items: [loose] },
      [`POST ${TECH}/flags/evaluate`]: { decisions: [{ key: 'dark-mode', name: 'Dark mode', on: false, reason: 'Not in production.' }] },
    });
    page();
    await userEvent.click(await screen.findByLabelText('Environment'));
    await userEvent.click(await screen.findByRole('option', { name: 'Production' }));
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    const decisions = await screen.findByRole('table', { name: 'Decisions' });
    expect(within(decisions).getByText('Off')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/flags/evaluate`)[0]?.body).toEqual({ email: '', environment: 'production' });
    api.set(`POST ${TECH}/flags/evaluate`, { decisions: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(await screen.findByText('No flags to check.')).toBeInTheDocument();
    api.set(`POST ${TECH}/flags/evaluate`, { status: 500, body: { error: 'Evaluation failed.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(await screen.findByText('Evaluation failed.')).toBeInTheDocument();
  });
});
