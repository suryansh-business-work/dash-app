import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, M, member, page } from './fixtures.ts';
import { placeholders, WhatsappTemplates } from './WhatsappTemplates.tsx';

const order = record({ name: 'order_update', channel: 'whatsapp', category: 'utility', language: 'en', status: 'approved', header: 'text', headerText: 'Your order', body: 'Hi {{1}}, order {{2}} left.', footerNote: 'Acme', buttons: '', variables: '[{"key":"1","sample":"Asha"},{"key":"2"}]' }, { id: 't1', version: 2 });
const offer = record({ name: 'big_offer', channel: 'whatsapp', category: 'legal', status: 'strange', body: 'Sale' }, { id: 't2' });
const LIST = `GET ${M}/templates`;
const SAVE = `PUT ${M}/templates/t1`;
const admin = sessionAs('communications', 'admin');
const open = (session = member) => renderPage(<WhatsappTemplates title="WhatsApp templates" />, { definition, session });
const saved = ({ body }: { body: unknown }) => ({ ...order, values: (body as { values: object }).values, version: 3 });
const choose = async (label: string | RegExp, option: string) => {
  await userEvent.click(screen.getByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

describe('WhatsApp templates', () => {
  it('lists and searches templates and shows one as a phone does', async () => {
    const api = mockApi({ [LIST]: page([order, offer]) });
    open();
    const list = await screen.findByRole('list', { name: 'WhatsApp templates' });
    expect(within(list).getAllByRole('button').map((b) => b.textContent)).toEqual(['big_offerLegalDraft', 'order_updateUtilityApproved']);
    expect(api.to(LIST)[0]!.query.get('f.channel')).toBe('whatsapp');
    await userEvent.type(screen.getByLabelText('Search'), 'zzz');
    expect(screen.getByText('No template matches.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Search'));
    await userEvent.click(screen.getByText('order_update'));
    const phone = screen.getByRole('figure', { name: 'WhatsApp preview' });
    expect(phone).toHaveTextContent('Your orderHi Asha, order {{2}} left.Acme');
    await userEvent.type(screen.getByLabelText('Sample for {{2}}'), '#42');
    expect(phone).toHaveTextContent('order #42 left');
    await userEvent.click(screen.getByRole('button', { name: 'Dark' }));
    await userEvent.click(screen.getByRole('button', { name: 'Dark' }));
    expect(phone).toHaveStyle({ backgroundColor: 'rgb(11, 20, 26)' });
    expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByText('big_offer'));
    expect(screen.getByRole('combobox', { name: 'Category' })).toHaveTextContent('Legal');
  });

  it('checks what WhatsApp refuses, then saves header, buttons and samples', async () => {
    const api = mockApi({ [LIST]: page([order]), [SAVE]: saved });
    open();
    await userEvent.click(await screen.findByText('order_update'));
    const body = screen.getByLabelText(/^Message/);
    fireEvent.change(body, { target: { value: 'Hi {{1}}, order {{3}}' } });
    expect(screen.getByText(/This template is approved/)).toBeInTheDocument();
    await choose('Header', 'Image');
    await userEvent.click(screen.getByRole('button', { name: 'Add a button' }));
    await choose('What it does', 'Open a website');
    await userEvent.type(screen.getByLabelText('Web address'), 'acme');
    await userEvent.click(screen.getByRole('button', { name: 'Add a button' }));
    await userEvent.click(screen.getAllByRole('combobox', { name: 'What it does' })[1]!);
    await userEvent.click(await screen.findByRole('option', { name: 'Call a number' }));
    await userEvent.type(screen.getByLabelText('Phone number'), '12');
    for (const [i, t] of ['Shop', 'Call us'].entries()) await userEvent.type(screen.getAllByLabelText('Button text')[i]!, t);
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(screen.getByText('Number the parts in order: {{1}}, {{2}}, {{3}} …')).toBeInTheDocument();
    expect(screen.getByText('Enter the https address of the file')).toBeInTheDocument();
    expect(screen.getByText('Enter a web address that starts with https://')).toBeInTheDocument();
    expect(screen.getByText('Enter the number with its country code')).toBeInTheDocument();
    expect(api.to(SAVE)).toHaveLength(0);
    fireEvent.change(body, { target: { value: 'Hi {{1}}' } });
    await userEvent.type(screen.getByLabelText('Address of the file'), 'https://acme.com/a.png');
    fireEvent.change(screen.getByLabelText('Web address'), { target: { value: 'https://acme.com' } });
    fireEvent.change(screen.getByLabelText('Phone number'), { target: { value: '+91 98765 43210' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('All changes saved')).toBeInTheDocument();
    const { values, version } = api.to(SAVE)[0]!.body as { values: Record<string, string>; version: number };
    expect(version).toBe(2);
    expect(values).toMatchObject({ header: 'image', headerText: '', mediaUrl: 'https://acme.com/a.png', body: 'Hi {{1}}', footerNote: 'Acme' });
    expect(JSON.parse(values.variables!)).toEqual([{ key: '1', sample: 'Asha' }]);
    expect(JSON.parse(values.buttons!)).toEqual([{ text: 'Shop', kind: 'url', value: 'https://acme.com' }, { text: 'Call us', kind: 'phone', value: '+91 98765 43210' }]);
  });

  it('asks for a header line and keeps no media for a text header', async () => {
    const api = mockApi({ [LIST]: page([order]), [SAVE]: saved });
    open();
    await userEvent.click(await screen.findByText('order_update'));
    await userEvent.clear(screen.getByLabelText('Header text'));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(screen.getByText('Write the header line')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Header text'), 'News');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(SAVE)).toHaveLength(1));
    expect((api.to(SAVE)[0]!.body as { values: object }).values).toMatchObject({ header: 'text', headerText: 'News', mediaUrl: '', buttons: '' });
  });

  it('creates a template', async () => {
    const made = record({ name: 'visit_reminder', channel: 'whatsapp', category: 'marketing', body: 'Hello {{1}}, ', status: 'draft' }, { id: 't3' });
    const api = mockApi({ [LIST]: page([]), [`POST ${M}/templates`]: made });
    open();
    expect(await screen.findByText('No WhatsApp templates yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New template' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await within(dialog).findByText('Give the template a name of at least 2 characters')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/Name/), 'visit_reminder');
    await userEvent.type(within(dialog).getByLabelText(/Description/), 'A day before a visit');
    await choose('Category', 'Marketing');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await screen.findByRole('heading', { name: 'visit_reminder' })).toBeInTheDocument();
    expect((api.to(`POST ${M}/templates`)[0]!.body as { values: object }).values).toMatchObject({ channel: 'whatsapp', category: 'marketing', status: 'draft', description: 'A day before a visit' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'New template' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('sends a test to one number and says what became of it', async () => {
    const TEST = `POST ${API}/library/templates/t1/test-message`;
    const api = mockApi({ [LIST]: page([order]), [TEST]: { status: 422, body: { error: 'Check the highlighted fields', fields: { to: 'Enter one number with its country code', vars: 'Fill in the value of 2' } } } });
    open();
    await userEvent.click(await screen.findByText('order_update'));
    await userEvent.click(screen.getByRole('button', { name: 'Send test' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/WhatsApp number/), '98');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send test' }));
    expect(await within(dialog).findByText(/Fill in the value of 2$/)).toBeInTheDocument();
    expect(within(dialog).getByText('Enter one number with its country code')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('{{2}}'), '#42');
    api.set(TEST, { record: record({ status: 'held', error: 'WhatsApp sending is paused' }, { id: 'm1' }) });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send test' }));
    expect(await screen.findByText('Not sent yet: WhatsApp sending is paused')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('status')).getByRole('button', { name: 'Close' }));
    expect(api.to(TEST).at(-1)!.body).toEqual({ to: '98', vars: { 1: 'Asha', 2: '#42' } });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(TEST, { record: record({ status: 'queued' }, { id: 'm1' }) });
    await userEvent.click(screen.getByRole('button', { name: 'Send test' }));
    await userEvent.type(within(screen.getByRole('dialog')).getByLabelText(/WhatsApp number/), '98');
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Send test' }));
    expect(await screen.findByText(/Test queued/)).toBeInTheDocument();
  });

  it('deletes after a question, and shows what a save or delete was refused for', async () => {
    const api = mockApi({ [LIST]: page([order]), [`DELETE ${M}/templates/t1`]: { status: 409, body: { error: 'Someone saved this template first.' } } });
    open(admin);
    await userEvent.click(await screen.findByText('order_update'));
    const ask = async (button: string) => {
      await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: button }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await ask('Cancel');
    expect(api.to(`DELETE ${M}/templates/t1`)).toHaveLength(0);
    await ask('Delete');
    expect(await screen.findByText('Someone saved this template first.')).toBeInTheDocument();
    expect(api.to(`DELETE ${M}/templates/t1`)[0]!.query.get('version')).toBe('2');
    api.set(`DELETE ${M}/templates/t1`, { ok: true });
    await ask('Delete');
    expect(await screen.findByText('No WhatsApp templates yet.')).toBeInTheDocument();
  });

  it('starts a bare template as a draft, names a document, and says when a save never arrived', async () => {
    const bare = record({ name: 'bare', channel: 'whatsapp', body: 'Hi' }, { id: 't1' });
    mockApi({ [LIST]: page([bare]), [SAVE]: () => { throw new Error('offline'); } });
    open();
    await userEvent.click(await screen.findByText('bare'));
    expect(screen.getByRole('combobox', { name: 'Status' })).toHaveTextContent('Draft');
    await choose('Header', 'Document');
    await userEvent.type(screen.getByLabelText('File name'), 'Invoice.pdf');
    await userEvent.type(screen.getByLabelText('Address of the file'), 'https://acme.com/i.pdf');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(screen.getByText('Unsaved changes')).toBeInTheDocument();
  });

  it('sends one to WhatsApp for approval and shows what WhatsApp says', async () => {
    const ACCOUNTS = `GET ${API}/whatsapp/accounts`;
    const SUBMIT = `POST ${API}/whatsapp/templates/t1/submit`;
    const account = (id: string, name: string, writes = '') => ({ id, name, provider: 'Meta', templates: { writes } });
    const draft = { ...order, values: { ...order.values, status: 'draft' } };
    const after = (version: number, status: string, approvalNote = '', submittedTo = 'w2') => ({ ...draft, version, values: { ...draft.values, status, approvalNote, submittedTo } });
    const api = mockApi({ [LIST]: page([draft]), [ACCOUNTS]: { items: [account('w1', 'Main'), account('w2', 'Second'), account('w3', 'Old', 'Write them at Wati.')] } });
    open(admin);
    await userEvent.click(await screen.findByText('order_update'));
    const ask = async () => {
      await userEvent.click(screen.getByRole('button', { name: 'Send for approval' }));
      return within(await screen.findByRole('dialog'));
    };
    const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    let dialog = await ask();
    expect(dialog.getByText('Old: Write them at Wati.')).toBeInTheDocument();
    expect(dialog.getByRole('combobox', { name: 'WhatsApp connection' })).toHaveTextContent('Main (Meta)');
    await choose('WhatsApp connection', 'Second (Meta)');
    api.set(SUBMIT, { status: 422, body: { error: 'Check the form.', fields: { variables: 'Give a sample for every variable' } } });
    await userEvent.click(dialog.getByRole('button', { name: 'Send for approval' }));
    expect(await dialog.findByText('Check the form. Give a sample for every variable')).toBeInTheDocument();
    api.set(SUBMIT, after(3, 'rejected', 'Too promotional'));
    await userEvent.click(dialog.getByRole('button', { name: 'Send for approval' }));
    expect(await screen.findByText(/^WhatsApp rejected it/)).toBeInTheDocument();
    expect(api.to(SUBMIT).at(-1)!.body).toEqual({ connection: 'w2' });
    await closed();
    expect(screen.getByText('Too promotional')).toBeInTheDocument();
    dialog = await ask();
    expect(dialog.getByRole('combobox', { name: 'WhatsApp connection' })).toHaveTextContent('Second (Meta)');
    api.set(SUBMIT, after(4, 'pending-approval', 'In review'));
    await userEvent.click(dialog.getByRole('button', { name: 'Send for approval' }));
    expect(await screen.findByText(/^Sent for approval/)).toBeInTheDocument();
    await closed();
    expect(screen.getByText('In review')).toBeInTheDocument();
    dialog = await ask();
    api.set(SUBMIT, after(5, 'approved'));
    await userEvent.click(dialog.getByRole('button', { name: 'Send for approval' }));
    expect(await screen.findByText('WhatsApp approved it.')).toBeInTheDocument();
    await closed();
    expect(screen.queryByRole('button', { name: 'Send for approval' })).not.toBeInTheDocument();
  });

  it('says when no connection can send a template', async () => {
    const ACCOUNTS = `GET ${API}/whatsapp/accounts`;
    const api = mockApi({ [LIST]: page([{ ...order, values: { ...order.values, status: 'draft' } }]), [ACCOUNTS]: { status: 504, body: { error: 'Integrations did not answer in time.' } } });
    open(admin);
    await userEvent.click(await screen.findByText('order_update'));
    await userEvent.click(screen.getByRole('button', { name: 'Send for approval' }));
    expect(await screen.findByText('Integrations did not answer in time.')).toBeInTheDocument();
    api.set(ACCOUNTS, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    const dialog = within(await screen.findByRole('dialog'));
    expect(dialog.getByText('No connection can send templates for approval.')).toBeInTheDocument();
    expect(dialog.getByRole('button', { name: 'Send for approval' })).toBeDisabled();
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows a list that failed to load', async () => {
    mockApi({ [LIST]: { status: 500, body: { error: 'The database is not answering.' } } });
    open();
    expect(await screen.findByText('The database is not answering.')).toBeInTheDocument();
    expect(placeholders('{{10}} {{2}} {{1}}')).toEqual(['1', '2', '10']);
  });
});
