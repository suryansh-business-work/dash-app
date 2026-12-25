import { mockApi, record } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { PromptRow } from './api.ts';
import { API, member, pageOf, prompt, promptDetail, show } from './fixtures.ts';
import { PromptDialog } from './promptForm.tsx';
import { Prompts } from './Prompts.tsx';

const LIST = `GET ${API}/prompts`;
const page = (items: PromptRow[] = [prompt()]) => ({ ...pageOf(items), counts: { feature: 4, library: 12, archived: 2 } });
const type = (dialog: HTMLElement, label: string | RegExp, value: string) => fireEvent.change(within(dialog).getByLabelText(label), { target: { value } });
const choose = async (within_: ReturnType<typeof within>, name: string | RegExp, option: string) => {
  await userEvent.click(within_.getByRole('combobox', { name }));
  await userEvent.click(screen.getByRole('option', { name: option }));
};

describe('the prompt library', () => {
  it('lists prompts with their category, status, quality and use', async () => {
    mockApi({ [LIST]: page([
      prompt(),
      prompt({ id: 'p2', title: 'Reply system', key: 'support.reply.system', kind: 'feature', role: 'system', description: '', category: 'support', status: 'draft', edited: true, score: null }),
      prompt({ id: 'p3', title: 'Old one', description: '', status: 'deprecated' }),
      prompt({ id: 'p4', title: 'Odd one', status: 'retired' as 'draft' }),
    ]) });
    show(<Prompts title="Prompts" />);
    const table = await screen.findByRole('table', { name: 'Prompts' });
    const row = async (title: string) => (await within(table).findByText(title)).closest('tr')!;
    expect(await row('Cold email')).toHaveTextContent('Approved');
    expect(within(await row('Cold email')).getByRole('img', { name: 'Quality: 72 out of 100' })).toBeInTheDocument();
    expect(await row('Reply system')).toHaveTextContent('support.reply.system');
    expect(await row('Reply system')).toHaveTextContent('Edited');
    expect(await row('Reply system')).toHaveTextContent('System');
    expect(await row('Old one')).toHaveTextContent('Archived');
    expect(await row('Odd one')).toHaveTextContent('retired');
    expect(screen.getByRole('tab', { name: 'All (16)' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Archived (2)' })).toBeInTheDocument();
  });

  it('asks the server for a tab, a category, a turn, an order and a search', async () => {
    const api = mockApi({ [LIST]: page([]) });
    show(<Prompts title="Prompts" />);
    expect(await screen.findByText('No prompts here yet.')).toBeInTheDocument();
    const last = () => Object.fromEntries(api.to(LIST).at(-1)!.query);
    expect(last()).toEqual({ tab: 'all', page: '0', pageSize: '25' });
    await userEvent.click(screen.getByRole('tab', { name: /^Sent by AI features/ }));
    await choose(screen, 'Category', 'Sales');
    await choose(screen, 'Turn', 'User');
    await choose(screen, 'Order', 'Title');
    await userEvent.type(screen.getByPlaceholderText('Title, text, key or tag'), 'mail');
    await waitFor(() => expect(last()).toEqual({ tab: 'feature', category: 'sales', role: 'user', sort: 'title', q: 'mail', page: '0', pageSize: '25' }));
  });

  it('opens a prompt on its own page, from its name or its row', async () => {
    const api = mockApi({ [LIST]: page(), [`GET ${API}/prompts/p1`]: promptDetail(), [`POST ${API}/prompts/p1/events`]: {} });
    const view = show(<Prompts title="Prompts" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Cold email' }));
    expect(await screen.findByRole('heading', { name: 'Cold email' })).toBeInTheDocument();
    expect(api.to(`POST ${API}/prompts/p1/events`)[0]?.body).toEqual({ action: 'view' });
    view.unmount();
    show(<Prompts title="Prompts" />);
    await userEvent.click(await screen.findByText('12'));
    expect(await screen.findByRole('heading', { name: 'Cold email' })).toBeInTheDocument();
  });

  it('writes a new prompt and opens it', async () => {
    const api = mockApi({
      [LIST]: page([]), [`POST ${API}/m/prompts`]: record({ title: 'Cold email' }, { id: 'p1' }), [`GET ${API}/prompts/p1`]: promptDetail(), [`POST ${API}/prompts/p1/events`]: {},
    });
    show(<Prompts title="Prompts" />, { session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'New prompt' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'New prompt' }));
    const dialog = screen.getByRole('dialog', { name: 'New prompt' });
    // Only admins write the prompts AI features send.
    expect(within(dialog).queryByRole('combobox', { name: 'Who uses it' })).not.toBeInTheDocument();
    expect(within(dialog).getByText(/No placeholders: write/)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Write the prompt.')).toBeInTheDocument();
    type(dialog, /^Title/, 'Cold email');
    type(dialog, /^Prompt/, 'Write to {{name}}');
    expect(within(dialog).getByText(/5 tokens or so\. Filled in on each call:/)).toBeInTheDocument();
    // The preview beside it fills in the values that are tried; they are not saved.
    const preview = within(dialog).getByRole('region', { name: 'Preview' });
    expect(preview).toHaveTextContent('Write to {{name}}');
    type(dialog, 'Try name', 'Asha');
    expect(preview).toHaveTextContent('Write to Asha');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Category and status' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    await choose(within(dialog), 'Turn', 'User: what is asked');
    await choose(within(dialog), 'Category', 'Sales');
    type(dialog, 'Tags', 'mail, , lead');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await screen.findByRole('heading', { name: 'Cold email' })).toBeInTheDocument();
    expect(api.to(`POST ${API}/m/prompts`)[0]?.body).toEqual({ values: {
      title: 'Cold email', kind: 'library', key: null, role: 'user', category: 'sales', description: '', model: '', status: 'draft', tags: ['mail', 'lead'], prompt: 'Write to {{name}}',
    } });
  });
});

describe('the prompt form', () => {
  it('asks for the key of a prompt an AI feature sends', async () => {
    const api = mockApi({ [`POST ${API}/m/prompts`]: record({}, { id: 'p9' }) });
    show(<PromptDialog record={null} onDone={() => {}} onClose={() => {}} />);
    const dialog = screen.getByRole('dialog');
    await choose(within(dialog), 'Who uses it', 'An AI feature, by its key');
    type(dialog, /^Title/, 'Reply');
    type(dialog, /^Prompt/, 'Be kind.');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Give the key the AI feature reads it by.')).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
    type(dialog, 'Key', 'support.reply');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${API}/m/prompts`)[0]?.body).toMatchObject({ values: { kind: 'feature', key: 'support.reply' } }));
  });

  it('warns when a placeholder the feature fills in is gone', async () => {
    show(<PromptDialog record={record({ title: 'Reply', kind: 'feature', role: 'user', status: 'approved', tags: ['a', 'b'], prompt: 'Answer {{ticket}}', category: 'support' }, { id: 'p1' })} required={['ticket', 'name']} onDone={() => {}} onClose={() => {}} />);
    const dialog = screen.getByRole('dialog', { name: 'Change Reply' });
    expect(within(dialog).getByText('An AI feature sends this prompt: what you save is used from its next call.')).toBeInTheDocument();
    expect(within(dialog).getByText('Keep {{name}}: the AI feature fills this in.')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Tags')).toHaveValue('a, b');
  });
});
