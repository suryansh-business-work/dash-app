import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { Bots } from './Bots.tsx';
import { custom } from './custom.tsx';
import { API, bot, botRecord, graph, member, NUMBER, number, renderAt } from './fixtures.tsx';

const LIST = `GET ${API}/bots`;
const NUMBERS = { [`GET ${API}/numbers`]: { items: [number()] } };
const builder = { [`GET ${API}/bots/b1`]: { bot: botRecord(), graph, issues: [] } };
const table = () => screen.findByRole('table', { name: 'Bots' });

describe('the bots', () => {
  it('have a page for every custom section', () => {
    expect(Object.keys(custom)).toEqual(['header', 'bots', 'numbers', 'settings', 'chats', 'report', 'runs', 'log']);
  });

  it('show what each did and open in the builder', async () => {
    mockApi({
      ...NUMBERS, ...builder,
      [LIST]: { items: [bot({ description: 'Answers first', keywords: ['hi', 'hello'] }), { ...bot({ name: 'Sales', status: 'live', testMode: true, draftAt: '2026-12-10T10:00:00Z' }, { issues: 2, published: { version: 7, at: null } }), id: 'b2' }] },
    });
    renderAt(<Bots title="Bots" />);
    const rows = within(await table());
    expect(rows.getByText('Answers first')).toBeInTheDocument();
    expect(rows.getByText('hi, hello')).toBeInTheDocument();
    expect((await rows.findAllByText('Shop · +919800000000'))).toHaveLength(2);
    expect(rows.getByText('Live')).toBeInTheDocument();
    expect(rows.getByText('Test')).toBeInTheDocument();
    expect(rows.getByText('Changes not published')).toBeInTheDocument();
    expect(rows.getByText('7')).toBeInTheDocument();
    fireEvent.click(rows.getByText('Front desk'));
    expect(await screen.findByRole('button', { name: 'All bots' })).toBeInTheDocument();
    expect(screen.getByLabelText('address')).toHaveTextContent('/o/acme?bot=b1');
    await userEvent.click(screen.getByRole('button', { name: 'All bots' }));
    expect(await table()).toBeInTheDocument();
  });

  it('say when there are none, and a failed load can be tried again', async () => {
    const api = mockApi({ [LIST]: { status: 500, body: { error: 'Try later' } } });
    renderAt(<Bots title="Bots" />);
    expect(await screen.findByText('Try later')).toBeInTheDocument();
    api.set(LIST, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('No bots yet. Make one to answer customers by itself.')).toBeInTheDocument();
  });

  it('are made as a draft on the only number', async () => {
    const api = mockApi({ ...NUMBERS, ...builder, [LIST]: { items: [] }, [`POST ${API}/bots`]: { status: 422, body: { error: 'Some fields are not right.', fields: { numbers: 'Not connected.' } } } });
    renderAt(<Bots title="Bots" />);
    await screen.findByText(/No bots yet/);
    await waitFor(() => expect(api.to(`GET ${API}/numbers`)).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'New bot' }));
    const dialog = within(screen.getByRole('dialog', { name: 'New bot' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Create' }));
    expect(dialog.getByText('Name the bot.')).toBeInTheDocument();
    await userEvent.type(dialog.getByLabelText(/^Name/), ' Front desk ');
    await userEvent.type(dialog.getByLabelText('What it is for'), 'First answers');
    await userEvent.click(dialog.getByRole('button', { name: 'Create' }));
    expect(await dialog.findByText('Not connected.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/bots`)[0]!.body).toEqual({ values: { name: 'Front desk', description: 'First answers', numbers: [NUMBER] } });
    await userEvent.click(dialog.getByLabelText('Answers on'));
    await userEvent.click(screen.getByRole('option', { name: 'Shop · +919800000000' }));
    api.set(`POST ${API}/bots`, botRecord());
    await userEvent.click(dialog.getByRole('button', { name: 'Create' }));
    expect(await screen.findByRole('button', { name: 'All bots' })).toBeInTheDocument();
    expect(api.to(`POST ${API}/bots`)[1]!.body).toMatchObject({ values: { numbers: [] } });
  });

  it('start without a number when there are several, and the dialog can be left', async () => {
    mockApi({ [`GET ${API}/numbers`]: { items: [number(), { ...number({ number: '+911' }), id: 'n2' }] }, [LIST]: { items: [bot()] } });
    renderAt(<Bots title="Bots" />);
    await screen.findByText('Shop · +919800000000');
    await userEvent.click(screen.getByRole('button', { name: 'New bot' }));
    const dialog = within(screen.getByRole('dialog', { name: 'New bot' }));
    expect(dialog.queryByText('Shop · +919800000000')).toBeNull();
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('are copied and deleted by admins', async () => {
    const api = mockApi({ ...NUMBERS, [LIST]: { items: [bot()] }, [`POST ${API}/bots/b1/duplicate`]: botRecord({ name: 'Front desk (copy)' }, 'b2'), [`DELETE ${API}/bots/b1`]: { status: 500, body: { error: 'Not now' } } });
    renderAt(<Bots title="Bots" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Duplicate' }));
    expect(await screen.findByText('A copy is made as a draft.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(api.to(LIST)).toHaveLength(2));
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${API}/bots/b1`)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Delete Front desk?' })).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Not now')).toBeInTheDocument();
  });

  it('are started for one contact, whose chat opens', async () => {
    const api = mockApi({ ...NUMBERS, [LIST]: { items: [bot({ status: 'live', numbers: ['+911', NUMBER] })] }, [`POST ${API}/bots/b1/start`]: { chat: '9198-9177' } });
    renderAt(<Bots title="Bots" />, '/o/acme/bots', member);
    expect(await table()).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'New bot' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Delete' })).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Start for a contact' }));
    let dialog = within(screen.getByRole('dialog', { name: 'Start Front desk for a contact' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(await screen.findByRole('button', { name: 'Start for a contact' }));
    dialog = within(screen.getByRole('dialog', { name: 'Start Front desk for a contact' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Start' }));
    expect(dialog.getByText('Enter the phone number.')).toBeInTheDocument();
    await userEvent.type(dialog.getByRole('textbox', { name: /Phone/ }), '98765 43210');
    await userEvent.type(dialog.getByLabelText('Name'), 'Ravi');
    await userEvent.click(dialog.getByRole('combobox', { name: 'From' }));
    await userEvent.click(screen.getByRole('option', { name: 'Shop · +919800000000' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Start' }));
    await waitFor(() => expect(screen.getByLabelText('address')).toHaveTextContent('/o/acme/chats?chat=9198-9177'));
    expect(api.to(`POST ${API}/bots/b1/start`)[0]!.body).toEqual({ phone: '+91 98765 43210', number: NUMBER, name: 'Ravi' });
  });

  it('need a number to start from', async () => {
    mockApi({ [LIST]: { items: [bot({ status: 'live', numbers: null })] } });
    renderAt(<Bots title="Bots" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Start for a contact' }));
    const dialog = within(screen.getByRole('dialog'));
    await userEvent.type(dialog.getByRole('textbox', { name: /Phone/ }), '98765 43210');
    await userEvent.click(dialog.getByRole('button', { name: 'Start' }));
    expect(dialog.getByText('Choose the number that writes.')).toBeInTheDocument();
  });
});
