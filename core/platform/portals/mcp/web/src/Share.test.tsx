import { mockApi } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor } from '@testing-library/react';
import { ShareOffer } from './Share.tsx';
import { click, clipboard, offer } from './test/fixtures.ts';

const ASK = 'GET /api/shared/offer';
const DECIDE = 'POST /api/shared/decision';

function setup(routes = {}, code = 'abc def') {
  const api = mockApi({ [ASK]: offer(), [DECIDE]: { status: 'active', url: 'https://mcp.example.com/api/shared/shr_x/mcp', expiresAt: '2027-01-01T10:00:00Z' }, ...routes });
  render(<ShareOffer code={code} />);
  return api;
}

test('says who shared it, what it can do and how long, and allows it only on a yes', async () => {
  const copied = clipboard();
  const api = setup();
  expect(await screen.findByRole('heading', { name: 'Asha Rao shared “Orders for Acme” with you' })).toBeInTheDocument();
  expect(Object.fromEntries(api.to(ASK)[0]!.query)).toEqual({ code: 'abc def' });
  for (const text of ['Asha Rao (asha@acme.com)', 'Acme Corp', 'CRM', 'Mia at Acme', 'Leads and deals.', 'list_records', 'create_record', 'Adds a record.', '30 days from the day you allow it']) {
    expect(screen.getAllByText(text, { exact: false }).length).toBeGreaterThan(0);
  }
  expect(screen.getByText('Read and change')).toBeInTheDocument();
  expect(api.to(DECIDE)).toEqual([]);
  click('Allow');
  expect(await screen.findByRole('heading', { name: '“Orders for Acme” is allowed' })).toBeInTheDocument();
  expect(api.to(DECIDE)[0]!.body).toEqual({ code: 'abc def', allow: true });
  click('Copy Address');
  await waitFor(() => expect(copied).toHaveBeenCalledWith('https://mcp.example.com/api/shared/shr_x/mcp'));
  expect(screen.getByText(/It needs no other sign-in/)).toBeInTheDocument();
});

test('says no without making anything, and keeps the page open when the server refuses', async () => {
  const api = setup({ [DECIDE]: { status: 400, body: { error: 'This link was used already, or it ran out.' } } });
  await screen.findByText('Allow');
  click('Do not allow');
  expect(await screen.findByText('This link was used already, or it ran out.')).toBeInTheDocument();
  expect(api.to(DECIDE)[0]!.body).toEqual({ code: 'abc def', allow: false });
  api.set(DECIDE, { status: 'declined' });
  click('Do not allow');
  expect(await screen.findByText('Nothing was allowed. The link no longer works.')).toBeInTheDocument();
});

test('a connector that has no end date or an unnamed sharer still reads well, and an allowed one shows no end', async () => {
  setup({ [ASK]: offer({ by: { name: '', email: 'asha@acme.com' }, portal: { id: 'crm', name: null, summary: null }, offerEndsAt: null }), [DECIDE]: { status: 'active', url: 'https://x.example/m' } });
  expect(await screen.findByRole('heading', { name: 'asha@acme.com shared “Orders for Acme” with you' })).toBeInTheDocument();
  expect(screen.getAllByText('crm').length).toBeGreaterThan(0);
  click('Allow');
  expect(await screen.findByText(/It works until \./)).toBeInTheDocument();
});

test.each([
  ['active', /allowed already/], ['declined', /was not allowed/], ['expired', /has run out/], ['revoked', /stopped it/],
] as const)('a link that was answered (%s) cannot be answered again', async (status, text) => {
  setup({ [ASK]: offer({ status }) });
  expect(await screen.findByText(text)).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Allow' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Do not allow' })).toBeDisabled();
});

test('a link that is not known says so', async () => {
  setup({ [ASK]: { status: 404, body: { error: 'This link does not work (any more).' } } });
  expect(await screen.findByText('This link does not work (any more).')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Allow' })).toBeNull();
});
