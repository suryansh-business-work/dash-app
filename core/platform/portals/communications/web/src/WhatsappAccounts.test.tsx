import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, member } from './fixtures.ts';
import { WhatsappAccounts } from './WhatsappAccounts.tsx';
import type { Account } from './whatsappApi.ts';

const LIST = `GET ${API}/whatsapp/accounts`;
const boss = sessionAs('communications', 'admin', 'boss@acme.com');
const account = (id: string, name: string, more: Partial<Account> = {}): Account => ({
  id, name, provider: 'AiSensy', works: true, problem: '', isDefault: false, balance: null, tells: { number: true, balance: true, status: true },
  templates: { count: 12, at: '2026-12-19T10:00:00Z', error: '', reads: '', writes: '' }, ...more,
});
const main = account('w1', 'Main', { isDefault: true, balance: { amount: 4.5, currency: 'USD', low: true, at: null } });
const open = (items: Account[] = [main], session = boss) => {
  const api = mockApi({ [LIST]: { items } });
  renderPage(<WhatsappAccounts title="WhatsApp numbers" />, { definition, session });
  return api;
};
const card = async (name: string) => within((await screen.findByRole('heading', { name })).closest('.MuiPaper-root') as HTMLElement);

describe('WhatsApp numbers', () => {
  it('shows how each connection stands without asking its provider', async () => {
    open([
      main,
      account('w2', 'Second', { provider: 'Meta', balance: { amount: 20, currency: 'USD', low: false, at: '2026-12-19T09:00:00Z' }, tells: { number: true, balance: false, status: false }, templates: { count: 3, at: null, error: 'The token has no right to read them.', reads: '', writes: '' } }),
      account('w3', 'Third', { works: false, problem: 'It is switched off in Integrations.', tells: { number: false, balance: false, status: false }, templates: { count: null, at: null, error: '', reads: 'Read them in its own dashboard.', writes: 'Write them in its own dashboard.' } }),
      account('w4', 'Fourth', { balance: { amount: 8, currency: 'USD', low: false, at: null }, templates: { count: null, at: null, error: '', reads: '', writes: '' } }),
      account('w5', 'Fifth'),
    ], member);
    const first = await card('Main');
    expect(first.getByText('AiSensy · Used unless another is chosen')).toBeInTheDocument();
    expect(first.getByText(/^Only \$4\.50 of credit left/)).toBeInTheDocument();
    expect(first.getByText(/^12 templates, read /)).toBeInTheDocument();
    expect(first.getByText('Works')).toBeInTheDocument();
    const second = await card('Second');
    expect(second.getByText(/^Credit: \$20/)).toHaveTextContent(/ on /);
    expect(second.getByText('3 templates.')).toBeInTheDocument();
    expect(second.getByText('The token has no right to read them.')).toBeInTheDocument();
    expect(second.getByText(/reports deliveries by itself/)).toBeInTheDocument();
    const third = await card('Third');
    expect(third.getByText('Does not work')).toBeInTheDocument();
    expect(third.getByText('It is switched off in Integrations.')).toBeInTheDocument();
    expect(third.getByText(/does not tell its credit here/)).toBeInTheDocument();
    expect(third.getByText('Read them in its own dashboard.')).toBeInTheDocument();
    expect(third.getByText('Write them in its own dashboard.')).toBeInTheDocument();
    const fourth = await card('Fourth');
    expect(fourth.getByText('Credit: $8.00')).toBeInTheDocument();
    expect(fourth.getByText('Templates: not read yet.')).toBeInTheDocument();
    expect((await card('Fifth')).getByText('Credit: not asked yet.')).toBeInTheDocument();
    expect(screen.getByText(/Only owners and admins/)).toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });

  it('checks a number now and says what is wrong', async () => {
    const api = open();
    const look = { account: { ...main, balance: { amount: 90, currency: 'USD', low: false, at: null } }, number: [{ id: 'quality', state: 'warn', label: 'Quality of the number', detail: 'Medium' }], checks: [{ id: 'webhook', state: 'ok', label: 'Delivery reports arrive', detail: '' }] };
    api.set(`POST ${API}/whatsapp/accounts/w1/look`, look);
    await userEvent.click(await screen.findByRole('button', { name: 'Check now: Main' }));
    const number = await screen.findByRole('list', { name: 'Number' });
    expect(within(number).getByRole('listitem')).toHaveTextContent('Quality of the numberMediumLook at this');
    expect(within(screen.getByRole('list', { name: 'Checks' })).getByRole('listitem')).toHaveTextContent('Delivery reports arriveGood');
    expect(screen.getByText('Credit: $90.00')).toBeInTheDocument();
    api.set(`POST ${API}/whatsapp/accounts/w1/look`, { ...look, number: [], checks: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Check now: Main' }));
    await waitFor(() => expect(screen.queryByRole('list', { name: 'Checks' })).not.toBeInTheDocument());
    api.set(`POST ${API}/whatsapp/accounts/w1/look`, { status: 400, body: { error: 'The provider does not answer.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Check now: Main' }));
    expect(await screen.findByText('The provider does not answer.')).toBeInTheDocument();
  });

  it('asks what became of messages, and reads the templates again', async () => {
    const api = open();
    api.set(`POST ${API}/whatsapp/accounts/w1/reconcile`, { asked: 7, news: 2 });
    const ask = await screen.findByRole('button', { name: 'Ask what became of messages: Main' });
    await userEvent.click(ask);
    expect(await screen.findByText('Asked about 7 messages; 2 changed. The log shows them.')).toBeInTheDocument();
    api.set(`POST ${API}/whatsapp/accounts/w1/reconcile`, { asked: 0, news: 0 });
    await userEvent.click(ask);
    expect(await screen.findByText('No message waits for news.')).toBeInTheDocument();
    api.set(`POST ${API}/whatsapp/accounts/w1/templates`, { count: 14, busy: false });
    api.set(LIST, { items: [{ ...main, templates: { ...main.templates, count: 14 } }] });
    await userEvent.click(screen.getByRole('button', { name: 'Read templates again: Main' }));
    expect(await screen.findByText('14 templates read.')).toBeInTheDocument();
    expect(await screen.findByText(/^14 templates, read /)).toBeInTheDocument();
    api.set(`POST ${API}/whatsapp/accounts/w1/templates`, { count: 0, busy: true });
    await userEvent.click(screen.getByRole('button', { name: 'Read templates again: Main' }));
    expect(await screen.findByText('They are being read already.')).toBeInTheDocument();
  });

  it('says when there is none, and when they do not load', async () => {
    const api = mockApi({ [LIST]: { status: 504, body: { error: 'Integrations did not answer in time.' } } });
    renderPage(<WhatsappAccounts title="WhatsApp numbers" />, { definition, session: boss });
    expect(await screen.findByText('Integrations did not answer in time.')).toBeInTheDocument();
    api.set(LIST, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText(/^No WhatsApp connection yet/)).toBeInTheDocument();
  });
});
