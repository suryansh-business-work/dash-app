import { mockApi, record, renderPage, type ApiCall } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { admin, API, M, page } from '../fixtures.ts';
import { Newsletter } from './Newsletter.tsx';

vi.setConfig({ testTimeout: 30_000 });

const on = record({ email: 'asha@mail.com', name: 'Asha', signupSource: 'website-footer', status: 'subscribed' }, { id: 'n1', version: 1 });
const off = record({ email: 'ravi@mail.com', signupSource: 'admin', status: 'unsubscribed', unsubscribedAt: '2026-12-05T10:00:00Z' }, { id: 'n2', version: 3 });
const LIST = `GET ${M('subscribers')}`;
/** Counts by status, and the table's rows. */
const answers = (rows: Array<typeof on>) => (call: ApiCall) => {
  const status = call.query.get('f.status');
  return page(rows.filter((r) => !status || r.values.status === status));
};
const open = () => renderPage(<Newsletter title="Newsletter" />, admin);
const answer = async (label: string) => userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: label }));
/** The number of the tile with this label: tiles write their label as a caption. */
const stat = (label: string) => screen.getAllByText(label).find((el) => el.matches('.MuiTypography-caption') && el.nextSibling)!.nextSibling!.textContent;

describe('Newsletter', () => {
  it('counts and lists subscribers', async () => {
    const odd = record({ email: 'lee@mail.com', signupSource: 'other', status: 'unsubscribed' }, { id: 'n3' });
    mockApi({ [LIST]: answers([on, off, odd]) });
    open();
    const row = (await screen.findByText('asha@mail.com')).closest('tr')!;
    expect(within(row).getByText('Website footer')).toBeInTheDocument();
    expect(screen.getByText('Unsubscribed 5 Dec 2026')).toBeInTheDocument();
    await vi.waitFor(() => expect([stat('Subscribed'), stat('Unsubscribed')]).toEqual(['1', '2']));
  });

  it('unsubscribes and subscribes again after asking', async () => {
    const api = mockApi({ [LIST]: answers([on, off]), [`POST ${API}/subscribers/n1/status`]: on, [`POST ${API}/subscribers/n2/status`]: off });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Unsubscribe asha@mail.com' }));
    await answer('Cancel');
    expect(api.to(`POST ${API}/subscribers/n1/status`)).toHaveLength(0);
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Unsubscribe asha@mail.com' }));
    await answer('Unsubscribe');
    expect(await screen.findByText('asha@mail.com is unsubscribed')).toBeInTheDocument();
    expect(api.to(`POST ${API}/subscribers/n1/status`)[0]!.body).toEqual({ subscribed: false, version: 1 });
    await userEvent.click(await screen.findByRole('button', { name: 'Subscribe again ravi@mail.com' }));
    await answer('Subscribe');
    await vi.waitFor(() => expect(api.to(`POST ${API}/subscribers/n2/status`)[0]?.body).toEqual({ subscribed: true, version: 3 }));
  });

  it('adds someone by hand after checking the email', async () => {
    const api = mockApi({ [LIST]: answers([]), [`POST ${API}/subscribers`]: on });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Add subscriber' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/^Email/), 'nobody');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(within(dialog).getByText('Enter a valid email address')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Email/), '@Mail.com');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    await vi.waitFor(() => expect(api.to(`POST ${API}/subscribers`)[0]?.body).toEqual({ email: 'nobody@mail.com', name: null }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Add subscriber' }));
    await userEvent.type(within(screen.getByRole('dialog')).getByLabelText('Name'), 'Asha');
    expect(within(screen.getByRole('dialog')).getByLabelText('Name')).toHaveValue('Asha');
    await answer('Cancel');
    await answer('Yes, close');
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('searches by email', async () => {
    const api = mockApi({ [LIST]: answers([]) });
    open();
    expect(await screen.findByText('No subscriber here yet, or none matches.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Search by email or name'), 'asha');
    await vi.waitFor(() => expect(api.to(LIST).at(-1)!.query.get('q')).toBe('asha'), { timeout: 5000 });
  });

  it('shows the error when the list cannot load', async () => {
    mockApi({ [LIST]: { status: 500, body: { error: 'Subscribers are unavailable' } } });
    open();
    expect(await screen.findByText('Subscribers are unavailable')).toBeInTheDocument();
    expect(stat('Subscribed')).toBe('…');
  });

  it('shows why unsubscribing failed', async () => {
    mockApi({ [LIST]: answers([on]), [`POST ${API}/subscribers/n1/status`]: { status: 409, body: { error: 'Someone else changed this subscriber' } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Unsubscribe asha@mail.com' }));
    await answer('Unsubscribe');
    expect(await screen.findByText('Someone else changed this subscriber')).toBeInTheDocument();
  });
});
