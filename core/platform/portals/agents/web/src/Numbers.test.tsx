import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, bot, botRecord, member, number, renderAt } from './fixtures.tsx';
import { Numbers } from './Numbers.tsx';

const LIST = `GET ${API}/numbers`;
const SAVE = `PUT ${API}/numbers/n1`;

describe('the numbers', () => {
  it('say when none is connected, and a failed load can be tried again', async () => {
    const api = mockApi({ [LIST]: { status: 500, body: { error: 'Try later' } } });
    renderAt(<Numbers title="Numbers" />);
    expect(await screen.findByText('Try later')).toBeInTheDocument();
    api.set(LIST, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText(/No WhatsApp number yet/)).toBeInTheDocument();
  });

  it('show their bots and lead to their chats', async () => {
    mockApi({ [LIST]: { items: [
      number({ defaultBot: 'b1' }, { bots: [
        { id: 'b1', name: 'Front desk', status: 'live', testMode: true, keywords: ['hi', 'hello'] }, { id: 'b2', name: 'Night', status: 'paused', testMode: false, keywords: [] }] }),
      { ...number({ number: 'conn-9', label: 'Helpline', active: false }, { bots: [], chats: 0 }), id: 'n2' },
    ] } });
    renderAt(<Numbers title="Numbers" />, '/o/acme/numbers', member);
    const shop = within(await screen.findByRole('region', { name: 'Shop · +919800000000' }));
    expect(shop.getByText('Connected')).toBeInTheDocument();
    expect(shop.getByText('Default')).toBeInTheDocument();
    expect(shop.getByText('Test')).toBeInTheDocument();
    expect(shop.getByText('Words: hi, hello')).toBeInTheDocument();
    expect(shop.getByText('No trigger words')).toBeInTheDocument();
    expect(shop.getByRole('link', { name: 'Front desk' })).toHaveAttribute('href', '/o/acme/bots?bot=b1');
    expect(shop.getByRole('link', { name: '3 chats' })).toHaveAttribute('href', '/o/acme/chats?number=%2B919800000000');
    const line = within(screen.getByRole('region', { name: 'Helpline' }));
    expect(line.getByText('Not connected')).toBeInTheDocument();
    expect(line.getByText('No bot answers here: people answer every message.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Choose bots' })).toBeNull();
  });

  it('get their bots and default bot from admins', async () => {
    const api = mockApi({
      [LIST]: { items: [number({ defaultBot: 'b1' })] }, [`GET ${API}/bots`]: { items: [bot(), { ...bot({ name: 'Sales' }), id: 'b2' }] },
      [SAVE]: { status: 422, body: { error: 'Some fields are not right.', fields: { bots: 'Front desk is live and answers only on this number.' } } },
    });
    renderAt(<Numbers title="Numbers" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Choose bots' }));
    const dialog = within(screen.getByRole('dialog', { name: 'Bots on Shop · +919800000000' }));
    await waitFor(() => expect(api.to(`GET ${API}/bots`)).toHaveLength(1));
    await userEvent.click(dialog.getByLabelText('Bots'));
    await userEvent.click(await screen.findByRole('option', { name: 'Sales' }));
    await userEvent.click(screen.getByRole('option', { name: 'Front desk' }));
    await userEvent.keyboard('{Escape}');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Front desk is live and answers only on this number.')).toBeInTheDocument();
    expect(api.to(SAVE)[0]!.body).toEqual({ bots: ['b2'], defaultBot: null });
    await userEvent.click(dialog.getByRole('combobox', { name: 'Default bot' }));
    await userEvent.click(screen.getByRole('option', { name: 'Sales' }));
    api.set(SAVE, number());
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The number is saved.')).toBeInTheDocument();
    expect(api.to(SAVE)[1]!.body).toEqual({ bots: ['b2'], defaultBot: 'b2' });
    await waitFor(() => expect(api.to(LIST)).toHaveLength(2));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(await screen.findByRole('button', { name: 'Choose bots' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('switch their bots on and off', async () => {
    const STATUS = `POST ${API}/bots/b1/status`;
    const linked = (status: string) => ({ items: [number({}, { bots: [{ id: 'b1', name: 'Front desk', status, testMode: false, keywords: [] }] })] });
    const api = mockApi({ [LIST]: linked('live'), [STATUS]: botRecord({ status: 'paused' }) });
    renderAt(<Numbers title="Numbers" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Pause' }));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Pause Front desk?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(STATUS)).toHaveLength(0);
    api.set(LIST, linked('paused'));
    await userEvent.click(screen.getByRole('button', { name: 'Pause' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Pause' }));
    expect(await screen.findByText('The bot is paused and its runs have ended.')).toBeInTheDocument();
    const on = async () => {
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      await userEvent.click(await screen.findByRole('button', { name: 'Go live' }));
      await userEvent.click(within(screen.getByRole('dialog', { name: 'Switch Front desk on?' })).getByRole('button', { name: 'Go live' }));
    };
    api.set(STATUS, { status: 422, body: { error: 'Fix the bot\'s problems before it goes live.', issues: [{ node: 'hi', message: 'Write the message' }] } });
    await on();
    expect(await screen.findByText(/before it goes live\. Write the message\./, undefined, { timeout: 10_000 })).toBeInTheDocument();
    api.set(STATUS, { status: 409, body: null });
    await on();
    await waitFor(() => expect(api.to(STATUS)).toHaveLength(3));
    api.set(STATUS, botRecord({ status: 'live' }));
    api.set(LIST, linked('live'));
    await on();
    expect(await screen.findByText('Pause')).toBeInTheDocument();
    expect(api.to(STATUS).map((c) => c.body)).toEqual([{ status: 'paused' }, { status: 'live' }, { status: 'live' }, { status: 'live' }]);
  });

  it('name their bots from the link while the bots load', async () => {
    mockApi({ [LIST]: { items: [number()] } });
    renderAt(<Numbers title="Numbers" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Choose bots' }));
    expect(within(screen.getByRole('dialog')).getByText('Front desk')).toBeInTheDocument();
  });
});
