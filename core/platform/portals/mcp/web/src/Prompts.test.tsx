import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import type { Prompt } from './api.ts';
import { Coverage } from './Coverage.tsx';
import { Prices } from './Prices.tsx';
import { askedOf, Prompts, textOf } from './Prompts.tsx';
import { API, click, clipboard, show, type } from './test/fixtures.ts';

const LIST = `GET ${API}/prompts`;
const prompt = (extra: Partial<Prompt> = {}): Prompt => ({
  id: 'p1', name: 'Write to a customer', about: 'A friendly mail.', portal: null, own: true,
  parts: [{ text: 'Write to ' }, { value: 'customer_name', fallback: null }, { text: ' about ' }, { value: 'topic', fallback: 'the last order' }, { text: '. Thank ' }, { value: 'customer_name', fallback: null }], ...extra,
});
const ready = prompt({ id: 'look-around', name: 'Look around', about: '', own: false, portal: 'mcp', parts: [{ text: 'Call whoami.' }] });

test('a prompt is filled in, checked at its fields and copied', async () => {
  const writeText = clipboard();
  mockApi({ [LIST]: { items: [prompt(), ready], manage: true } });
  show(<Prompts title="Ready-made prompts" />);
  expect(await screen.findByRole('link', { name: 'Write your own' })).toHaveAttribute('href', '/o/acme/prompts');
  expect(within(screen.getByRole('region', { name: 'Acme Corp' })).getByText('Write to a customer')).toBeInTheDocument();
  click('Use "Write to a customer"');
  const dialog = within(await screen.findByRole('dialog'));
  expect(dialog.getByText('Empty: the last order')).toBeInTheDocument();
  click('Make the text');
  expect(await dialog.findByText('Fill this in.')).toBeInTheDocument();
  expect(dialog.queryByLabelText('Prompt')).toBeNull();
  type('Customer name', ' Ravi ');
  click('Make the text');
  expect(await dialog.findByLabelText('Prompt')).toHaveTextContent('Write to Ravi about the last order. Thank Ravi');
  click('Copy Prompt');
  await waitFor(() => expect(writeText).toHaveBeenCalledWith('Write to Ravi about the last order. Thank Ravi'));
  click('Close');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test('members use prompts but do not write them; search finds them; one without values is ready at once', async () => {
  const api = mockApi({ [LIST]: { items: [prompt(), ready], manage: false } });
  const page = show(<Prompts title="Ready-made prompts" />, 'member');
  await screen.findByText('Look around');
  expect(screen.queryByRole('link', { name: 'Write your own' })).toBeNull();
  type('Search', 'FRIENDLY customer');
  expect(screen.queryByText('Look around')).toBeNull();
  type('Search', 'payroll');
  expect(screen.getByText('Nothing matches.')).toBeInTheDocument();
  type('Search', '');
  click('Use "Look around"');
  expect(await screen.findByLabelText('Prompt')).toHaveTextContent('Call whoami.');
  page.unmount();
  api.set(LIST, { status: 500, body: { error: 'Down' } });
  show(<Prompts title="Ready-made prompts" />);
  expect(await screen.findByText('Down')).toBeInTheDocument();
});

test('a needed value that is still empty stays visible in the text', () => {
  expect(askedOf(prompt()).map((a) => a.value)).toEqual(['customer_name', 'topic']);
  expect(textOf(prompt(), { topic: 'a refund' })).toBe('Write to <customer_name> about a refund. Thank <customer_name>');
});

test('coverage names the portals and tools that fall short', async () => {
  const none = { tools: 0, read: 0, write: 0, confirm: 0, managers: 0, off: 0, unclear: [] };
  const at = '2026-12-01T10:00:00Z';
  const COVERAGE = `GET ${API}/coverage`;
  const portals = [
    { ...none, id: 'crm', name: 'CRM', at, tools: 5, read: 3, write: 1, confirm: 1, managers: 2, off: 1, unclear: [{ tool: 'move_lead', explained: true, values: ['id', 'to'] }, { tool: 'stats', explained: false, values: [] }] },
    { ...none, id: 'hr', name: 'HR', at: null }, { ...none, id: 'ai', name: 'AI', at }, { ...none, id: 'logs', name: 'Logs', at, tools: 2, read: 2 },
  ];
  const api = mockApi({ [COVERAGE]: { common: 20, portals } });
  const page = show(<Coverage title="Coverage" />);
  const rows = within(await screen.findByRole('table', { name: 'Portals' })).getAllByRole('row').slice(1).map((r) => r.children[1]!.textContent);
  expect(rows).toEqual(['2 not explained', 'Has not told its tools', 'Only the common tools', 'Complete']);
  expect(screen.getByText('2 / 4')).toBeInTheDocument();
  expect(screen.getByText('Not explained: id, to')).toBeInTheDocument();
  expect(screen.getByText('It does not say what it does.')).toBeInTheDocument();
  api.set(COVERAGE, { common: 20, portals: [portals[3]] });
  await click('Look again');
  expect(await screen.findByText('Every tool says what it does and what it needs.')).toBeInTheDocument();
  page.unmount();
  api.set(COVERAGE, { status: 403, body: { error: 'Only owners and admins of Acme Corp see this.' } });
  show(<Coverage title="Coverage" />, 'member');
  expect(await screen.findByText('Only owners and admins of Acme Corp see this.')).toBeInTheDocument();
});

const PRICES = `GET ${API}/prices`;
const SAVE = `PUT ${API}/prices`;
const unset = { input: null, output: null, currency: '', version: 0, savedBy: null, savedAt: null };

test('prices are saved as numbers, and wrong ones show at their field', async () => {
  const api = mockApi({ [PRICES]: unset, [SAVE]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { output: 'Fill in both prices, or none.' } } } });
  show(<Prices />);
  await screen.findByLabelText('Currency');
  type('A million tokens read', '-1');
  type('Currency', 'us');
  click('Save prices');
  expect(await screen.findByText('Choose an amount from 0 to 10000.')).toBeInTheDocument();
  expect(screen.getByText('Three letters, like USD.')).toBeInTheDocument();
  type('A million tokens read', '0.15');
  type('Currency', 'usd');
  click('Save prices');
  expect(await screen.findByText('Fill in both prices, or none.')).toBeInTheDocument();
  expect(api.to(SAVE)[0]!.body).toEqual({ input: 0.15, output: null, currency: 'USD', version: 0 });
  api.set(SAVE, { ...unset, input: 0.15, output: 15, currency: 'USD', version: 1, savedBy: 'asha@acme.com', savedAt: '2026-12-19T10:00:00Z' });
  type('A million tokens written', '15');
  click('Save prices');
  expect(await screen.findByText(/^Last changed by asha@acme.com/)).toBeInTheDocument();
  api.set(SAVE, { status: 409, body: { error: 'Changed.', current: { ...unset, input: 2, output: 3, currency: 'EUR', version: 7 } } });
  click('Save prices');
  await waitFor(() => expect(screen.getByLabelText('Currency')).toHaveValue('EUR'));
  expect(await screen.findByText(/^Someone else changed the prices/)).toBeInTheDocument();
});

test('members only read the prices; a failed load can be tried again', async () => {
  const api = mockApi({ [PRICES]: { ...unset, input: 3, output: 15, currency: 'USD', version: 1 } });
  const page = show(<Prices />, 'member');
  expect(await screen.findByLabelText('Currency')).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Save prices' })).toBeNull();
  page.unmount();
  api.set(PRICES, { status: 500, body: { error: 'Down' } });
  show(<Prices />);
  expect(await screen.findByText('Down')).toBeInTheDocument();
});
