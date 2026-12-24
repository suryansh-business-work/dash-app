import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import { API, definition, member, PROJECTS } from './fixtures.ts';
import { Inventory } from './Inventory.tsx';

const LIST = `GET ${API}/inventory`;
const open = () => renderPage(<Inventory title="Tests and mocks" />, { definition, session: member, path: '/o/acme/inventory' });
const count = (branch: string, tests: number) => ({
  branch, commit: 'abcdef1234567', link: '', at: '2026-12-10T10:00:00Z',
  places: [{ name: 'src/cart', files: 4, tests, mocks: 2 }, { name: 'src/tax', files: 3, tests: 0, mocks: 0 }, { name: 'docs', files: 0, tests: 0, mocks: 0 }],
});

it('shows the count of the main branch, and of another one', async () => {
  mockApi({ ...PROJECTS, [LIST]: { counts: [count('side', 7), count('main', 9), count('', 1)] } });
  open();
  const table = await screen.findByRole('table', { name: 'Tests and mocks by place' });
  expect(within(table).getByRole('row', { name: /src\/cart 4 9 2/ })).toBeInTheDocument();
  expect(within(table).getAllByText('None')).toHaveLength(1);
  fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Branch' }));
  await userEvent.click(await screen.findByRole('option', { name: 'side' }));
  expect(await screen.findByRole('row', { name: /src\/cart 4 7 2/ })).toBeInTheDocument();
});

it('takes the newest branch when the main one was not counted', async () => {
  mockApi({ ...PROJECTS, [LIST]: { counts: [count('side', 7)] } });
  open();
  expect(await screen.findByRole('row', { name: /src\/cart 4 7 2/ })).toBeInTheDocument();
});

it('says how to send the first count, after an error', async () => {
  const api = mockApi({ ...PROJECTS, [LIST]: { status: 500, body: { error: 'Try later.' } } });
  open();
  expect(await screen.findByText('Try later.')).toBeInTheDocument();
  api.set(LIST, { counts: [] });
  await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
  expect(await screen.findByText(/Nothing was counted yet/)).toBeInTheDocument();
});
