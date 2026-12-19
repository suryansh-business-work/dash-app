import { formatDate } from '@dashapp/platform-ui';
import { mockApi } from '@dashapp/platform-ui/testing';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { press } from './fixtures.ts';
import { PublicPage } from './PublicPage.tsx';

const PATH = '/api/t/abc';
const answer = (days = 30) => ({ kind: 'account-deletion', org: { name: 'Acme Corp', logo: null }, page: { title: 'Delete your account', intro: 'Invoices stay.', days } });
const SENT = { sent: true, ask: 'a1', minutes: 15 };

/** Opens the page, asks with an address and stands before the code. */
async function ask(post: object, keep = false) {
  const api = mockApi({ [`GET ${PATH}`]: answer(), [`POST ${PATH}`]: SENT });
  const view = render(<PublicPage token="abc" />);
  await screen.findByRole('heading', { name: 'Delete your account', level: 1 });
  if (keep) await press(document.body, 'I asked before and want to keep my account');
  await userEvent.type(screen.getByLabelText(/Your email/), 'gita@example.com');
  await press(document.body, 'Send me a code');
  await screen.findByText(/We sent a code to gita@example.com. It works for 15 minutes/);
  api.set(`POST ${PATH}`, post);
  await userEvent.type(screen.getByLabelText(/^Code/), '123 456');
  return { api, view };
}

describe('The page where somebody asks for deletion', () => {
  it('asks for an address, checks the code and says which day it happens', async () => {
    const { api } = await ask({ status: 422, body: { error: 'Check the form.', fields: { code: 'This code is wrong or no longer works.' } } });
    expect(screen.getByText('Invoices stay.')).toBeInTheDocument();
    await press(document.body, 'Confirm');
    expect(await screen.findByText('This code is wrong or no longer works.')).toBeInTheDocument();
    api.set(`POST ${PATH}`, { state: 'asked', day: '2027-01-18' });
    await press(document.body, 'Confirm');
    expect(await screen.findByText(new RegExp(`Your request is in. Your account is deleted on ${formatDate('2027-01-18')}`))).toBeInTheDocument();
    expect(api.to(`POST ${PATH}`).map((c) => c.body)).toEqual([
      { step: 'ask', email: 'gita@example.com', name: '', reason: '', website: '', keep: false },
      { step: 'confirm', ask: 'a1', code: '123456' }, { step: 'confirm', ask: 'a1', code: '123456' },
    ]);
  });

  it('takes a request back', async () => {
    const { api } = await ask({ state: 'kept' }, true);
    await press(document.body, 'Confirm');
    expect(await screen.findByText('Your request is taken back. Your account stays.')).toBeInTheDocument();
    expect(api.to(`POST ${PATH}`)[0]?.body).toMatchObject({ keep: true });
  });

  it('says when a request waits already, or none does', async () => {
    for (const [said, text] of [[{ state: 'waiting', day: null }, 'You asked for this before. Your account is deleted.'], [{ state: 'nothing' }, /nothing to take back/], [{ state: 'new-word' }, /nothing to take back/]] as const) {
      const { view } = await ask(said);
      await press(document.body, 'Confirm');
      expect(await screen.findByText(text)).toBeInTheDocument();
      view.unmount();
    }
  });

  it('checks the address, goes back for another one, and switches what is asked', async () => {
    await ask(SENT);
    await press(document.body, 'Use another address');
    await press(document.body, 'Send me a code');
    expect(await screen.findByText('Enter an email address like name@example.com.')).toBeInTheDocument();
    await press(document.body, 'I asked before and want to keep my account');
    expect(screen.queryByLabelText(/Why are you leaving/)).not.toBeInTheDocument();
    await press(document.body, 'Delete my account instead');
    expect(screen.getByLabelText(/Why are you leaving/)).toBeInTheDocument();
  });

  it('counts one day as a day', async () => {
    mockApi({ [`GET ${PATH}`]: answer(1) });
    render(<PublicPage token="abc" />);
    expect(await screen.findByText(/A day later the account is deleted/)).toBeInTheDocument();
  });
});
