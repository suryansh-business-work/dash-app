import { mockApi, record } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { uploadFile } from '../../../../ui/src/api.ts';
import { Checks } from './Checks.tsx';
import { allowance, API, FAILED, member, pageOf, show } from './fixtures.ts';

vi.mock('../../../../ui/src/api.ts', async (original) => ({ ...(await original<object>()), uploadFile: vi.fn() }));

const check = (values: Record<string, unknown> = {}, id = 'c1') => record({
  fileName: 'shop.png', image: { id: 'f1', name: 'shop.png', mime: 'image/png', size: 100 }, uploadedBy: 'asha@acme.com', folder: 'Website', status: 'completed', risk: 'medium', action: 'flagged',
  summary: 'A card may be seen.', model: 'vision-1', durationMs: 1500, checkedAt: '2026-12-02T10:00:00Z', ...values,
}, { id });
const bare = check({ fileName: 'old.png', image: null, uploadedBy: '', status: 'pending', risk: 'pending', action: 'none', summary: '', model: '', durationMs: null, checkedAt: null, folder: '' }, 'c2');
const broken = check({ fileName: 'odd.png', uploadedBy: 'ravi@acme.com', status: 'failed', risk: 'pending', action: 'none', error: 'The model did not give a verdict.' }, 'c3');
const LIST = `GET ${API}/m/checks`;
const NOTICE = `GET ${API}/monitoring/notice`;
const notice = { shown: true, label: 'Checked by AI', title: 'How we check', intro: 'A model looks first.', points: ['Low risk goes through.'], footnote: 'A person decides.', close: 'Understood' };
const open = (more: Parameters<typeof mockApi>[0] = {}, session?: typeof member) => {
  const api = mockApi({ [LIST]: pageOf([check(), bare, broken]), [`GET ${API}/staff`]: { items: [{ email: 'asha@acme.com', name: 'Asha Rao', role: 'member' }, { email: 'ravi@acme.com', name: '', role: 'member' }] }, [NOTICE]: notice, ...more });
  show(<Checks title="Upload checks" />, session ? { session } : {});
  return api;
};
const openRow = async (name: string) => {
  await userEvent.click(await screen.findByText(name));
  return within(await screen.findByRole('dialog', { name: new RegExp(name) }));
};
const confirmWith = async (name: string) => {
  const asks = await screen.findAllByRole('button', { name });
  await userEvent.click(asks.at(-1)!);
};

describe('Upload checks', () => {
  it('lists pictures with who uploaded them and what was found', async () => {
    open();
    const row = (await screen.findByText('shop.png')).closest('tr')!;
    expect(within(row).getByText('Asha Rao')).toBeInTheDocument();
    expect(within(row).getByText('Medium risk')).toBeInTheDocument();
    expect(within(row).getByText('Waits for a person')).toBeInTheDocument();
    expect(row.querySelector('img')).toHaveAttribute('src', expect.stringContaining('f1'));
    expect(screen.getByText('ravi@acme.com')).toBeInTheDocument();
    expect(screen.getByText('Could not be checked')).toBeInTheDocument();
    expect(screen.getByText('Waits for its check')).toBeInTheDocument();
  });

  it('keeps the addresses when the names cannot be read', async () => {
    open({ [`GET ${API}/staff`]: FAILED });
    expect(await screen.findByText('asha@acme.com')).toBeInTheDocument();
  });

  it('shows one picture, and looks at it again', async () => {
    const api = open({ [`POST ${API}/checks/c1/look`]: check({ risk: 'low', action: 'allowed', summary: 'Only a shop front.' }) });
    const drawer = await openRow('shop.png');
    expect(drawer.getByRole('img', { name: 'The picture shop.png' })).toBeInTheDocument();
    expect(drawer.getByText('A card may be seen.')).toBeInTheDocument();
    expect(drawer.getByText('1.5 s')).toBeInTheDocument();
    await userEvent.click(drawer.getByRole('button', { name: 'Check again' }));
    expect(await screen.findByText('Only a shop front.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Let it through' })).not.toBeInTheDocument();
    expect(api.to(`POST ${API}/checks/c1/look`)).toHaveLength(1);
    api.set(`POST ${API}/checks/c1/look`, FAILED);
    await userEvent.click(screen.getByRole('button', { name: 'Check again' }));
    expect(await screen.findByText('Something went wrong on our side. Try again.')).toBeInTheDocument();
  });

  it('opens the limit when the allowance is used up', async () => {
    const limit = { scope: 'person', key: 'dev@acme.com', reason: 'usd', limitUsd: 5, limitTokens: null, usedUsd: 5, usedTokens: 1, period: 'month', resetsAt: '2026-12-31T18:30:00Z', message: 'Used up.' };
    open({
      [`POST ${API}/checks/c1/look`]: { status: 422, body: { error: 'Used up.', limit } },
      [`GET ${API}/limits/me`]: { allowance: allowance(), usedText: '', limitText: '', period: '2026-12', resetsAt: '2026-12-31T18:30:00Z', enabled: true, requests: [] },
    });
    const drawer = await openRow('shop.png');
    await userEvent.click(drawer.getByRole('button', { name: 'Check again' }));
    const dialog = within((await screen.findByText('The AI limit is reached')).closest('[role="dialog"]') as HTMLElement);
    await userEvent.click(dialog.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByText('The AI limit is reached')).not.toBeInTheDocument());
  });

  it('lets a person decide, after a yes', async () => {
    const settle = `POST ${API}/checks/c1/settle`;
    const api = open({ [settle]: check({ action: 'blocked' }) });
    const drawer = await openRow('shop.png');
    await userEvent.click(drawer.getByRole('button', { name: 'Block it' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(api.to(settle)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByText('Block it?')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Block it' }));
    await confirmWith('Block it');
    expect(await screen.findByText('Blocked.')).toBeInTheDocument();
    expect(api.to(settle)[0]?.body).toEqual({ allow: false });
    api.set(settle, check({ action: 'allowed' }));
    await waitFor(() => expect(screen.queryByText('Block it?')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Let it through' }));
    await confirmWith('Let it through');
    expect(await screen.findByText('Let through.')).toBeInTheDocument();
    expect(api.to(settle)[1]?.body).toEqual({ allow: true });
  });

  it('deletes a check, and has nothing to look at without a picture', async () => {
    const api = open({ [`DELETE ${API}/m/checks/c2`]: { ok: true } });
    const drawer = await openRow('old.png');
    expect(drawer.getByText(/^Nobody named/)).toBeInTheDocument();
    expect(drawer.getByRole('button', { name: 'Check now' })).toBeDisabled();
    await userEvent.click(drawer.getByRole('button', { name: 'Delete' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByText('Delete this check?')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await confirmWith('Delete');
    await waitFor(() => expect(api.to(`DELETE ${API}/m/checks/c2`)).toHaveLength(1));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says why a check failed, and gives members nothing to press', async () => {
    open({}, member);
    const drawer = await openRow('odd.png');
    expect(drawer.getByText('The model did not give a verdict.')).toBeInTheDocument();
    expect(drawer.queryByRole('button', { name: 'Check again' })).not.toBeInTheDocument();
    await userEvent.click(drawer.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.queryByRole('button', { name: 'Check a picture' })).not.toBeInTheDocument();
  });

  it('tells who uploads that AI looks at the picture, unless the organization hides it', async () => {
    const api = open();
    await userEvent.click(await screen.findByRole('button', { name: 'Check a picture' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Checked by AI' }));
    const words = within(await screen.findByRole('dialog', { name: 'How we check' }));
    expect(words.getByText('A model looks first.')).toBeInTheDocument();
    expect(words.getByText('Low risk goes through.')).toBeInTheDocument();
    expect(words.getByText('A person decides.')).toBeInTheDocument();
    await userEvent.click(words.getByRole('button', { name: 'Understood' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'How we check' })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    // It cannot be read: the usual words, not none.
    api.set(NOTICE, { status: 500, body: { error: 'Down' } });
    await userEvent.click(await screen.findByRole('button', { name: 'Check a picture' }));
    await userEvent.click(await screen.findByRole('button', { name: 'AI checks uploads' }));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'How uploaded images are checked' })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    api.set(NOTICE, { ...notice, shown: false });
    await userEvent.click(await screen.findByRole('button', { name: 'Check a picture' }));
    await waitFor(() => expect(api.to(NOTICE)).toHaveLength(3));
    expect(screen.queryByRole('button', { name: /AI/ })).not.toBeInTheDocument();
  });

  it('leaves a picture of another portal there', async () => {
    const away = { ...check({ fileName: 'card.png', image: null, url: 'https://crm.dashapp.cloud/api/o/acme/files/f7', folder: 'crm / leads' }, 'c7'), source: 'crm.files:f7' };
    open({ [LIST]: pageOf([away]), [`POST ${API}/checks/c7/settle`]: { ...away, values: { ...away.values, action: 'allowed' }, version: 2 } });
    const drawer = await openRow('card.png');
    expect(drawer.getByRole('link', { name: 'Open the picture in its portal' })).toHaveAttribute('href', 'https://crm.dashapp.cloud/api/o/acme/files/f7');
    expect(drawer.getByText(/Its portal holds the picture back/)).toBeInTheDocument();
    expect(drawer.getByRole('button', { name: 'Check again' })).toBeEnabled();
    await userEvent.click(drawer.getByRole('button', { name: 'Let it through' }));
    await confirmWith('Let it through');
    await waitFor(() => expect(screen.queryByText(/Its portal holds the picture back/)).not.toBeInTheDocument());
  });

  it('has a picture of your own checked', async () => {
    vi.mocked(uploadFile).mockResolvedValue({ id: 'f9', name: 'new.png', mime: 'image/png', size: 3 });
    const api = open({ [`POST ${API}/m/checks`]: { status: 201, body: check() } });
    await userEvent.click(await screen.findByRole('button', { name: 'Check a picture' }));
    const dialog = within(screen.getByRole('dialog'));
    await userEvent.click(dialog.getByRole('button', { name: 'Add' }));
    expect(await dialog.findByText('Choose a picture.')).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Check a picture' }));
    const again = screen.getByRole('dialog');
    fireEvent.change(again.querySelector('input[type="file"]')!, { target: { files: [new File(['x'], 'new.png', { type: 'image/png' })] } });
    expect(await within(again).findByText('new.png')).toBeInTheDocument();
    await userEvent.type(within(again).getByLabelText(/Where it is used/), 'Shop');
    await userEvent.click(within(again).getByRole('button', { name: 'Add' }));
    expect(await screen.findByText('Added. It is checked within a minute or two.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/m/checks`)[0]?.body).toEqual({ values: { fileName: 'new.png', image: { id: 'f9' }, folder: 'Shop', surface: 'portal', uploadedBy: 'dev@acme.com' } });
  });
});
