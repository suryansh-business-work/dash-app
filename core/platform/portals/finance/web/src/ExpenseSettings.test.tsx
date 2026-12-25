import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { ExpenseSettings } from './ExpenseSettings.tsx';
import { admin, definition, FIN, M, member, toast } from './fixtures.ts';

const options = {
  category: [
    { kind: 'category', key: 'TRANSPORT', label: 'Transport', active: true, sortOrder: 1, id: null, builtIn: true, used: 12 },
    { kind: 'category', key: 'RENT', label: 'Office rent', active: false, sortOrder: 2, id: 'o1', builtIn: true },
    { kind: 'category', key: 'CLOUD', label: 'Cloud', active: true, sortOrder: 3, id: 'o2', builtIn: false, used: 0 },
    { kind: 'category', key: 'GIFTS', label: 'Gifts', active: true, sortOrder: 4, id: 'o3', builtIn: false, used: 2 },
  ],
};
const saved = record({ kind: 'category', key: 'RENT', label: 'Office rent', active: false, sortOrder: 2 }, { id: 'o1', version: 2 });
const page = (session = admin) => renderPage(<ExpenseSettings title="Expense settings" />, { session, definition });

describe('ExpenseSettings', () => {
  it('lists the options with whether they are on', async () => {
    mockApi({ [`GET ${FIN}/expense-options`]: options });
    page();
    const table = await screen.findByRole('table', { name: 'Categories' });
    expect(within(table).getByText('Office rent')).toBeInTheDocument();
    expect(within(table).getByText('Off')).toBeInTheDocument();
    expect(within(table).getByText('12')).toBeInTheDocument();
  });

  it('adds an option with its key in capitals', async () => {
    const api = mockApi({ [`GET ${FIN}/expense-options`]: options, [`POST ${M('expense-options')}`]: saved });
    page();
    const card = (await screen.findByRole('table', { name: 'Categories' })).closest('.MuiPaper-root') as HTMLElement;
    await userEvent.click(within(card).getByRole('button', { name: 'Add' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Label is required.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Label'), 'Cloud hosting');
    await userEvent.type(within(dialog).getByLabelText('Key'), 'cloud hosting');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await screen.findByRole('table', { name: 'Categories' });
    expect(api.to(`POST ${M('expense-options')}`)[0]?.body).toEqual({ values: { kind: 'category', key: 'CLOUD_HOSTING', label: 'Cloud hosting', sortOrder: 100, active: true } });
  });

  it('edits a saved option with its version', async () => {
    const api = mockApi({ [`GET ${FIN}/expense-options`]: options, [`GET ${M('expense-options')}/o1`]: saved, [`PUT ${M('expense-options')}/o1`]: saved });
    page();
    const table = await screen.findByRole('table', { name: 'Categories' });
    await userEvent.click(within(table).getByRole('button', { name: 'Edit Office rent' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByLabelText('Offered in the ledger'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await screen.findByRole('table', { name: 'Categories' });
    expect(api.to(`PUT ${M('expense-options')}/o1`)[0]?.body).toEqual({ values: { kind: 'category', key: 'RENT', label: 'Office rent', sortOrder: 2, active: true }, version: 2 });
  });

  it('deletes an added option no expense uses, after a question', async () => {
    const one = `${M('expense-options')}/o2`;
    const refusal = 'Used by 1 expense. Switch it off instead of deleting it.';
    const api = mockApi({ [`GET ${FIN}/expense-options`]: options, [`GET ${one}`]: record({ key: 'CLOUD' }, { id: 'o2', version: 3 }), [`DELETE ${one}`]: { status: 409, body: { error: refusal } } });
    page();
    const remove = async (answer: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Delete Cloud' }));
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete “Cloud”?' })).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await remove('Cancel');
    expect(screen.queryByRole('button', { name: 'Delete Gifts' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete Office rent' })).not.toBeInTheDocument();
    await remove('Delete');
    await toast(refusal);
    api.set(`DELETE ${one}`, { ok: true });
    await remove('Delete');
    await waitFor(() => expect(api.to(`GET ${FIN}/expense-options`)).toHaveLength(2));
    expect(api.to(`DELETE ${one}`)[1]?.query.get('version')).toBe('3');
  }, 20_000);

  it('lets members only read', async () => {
    mockApi({ [`GET ${FIN}/expense-options`]: options });
    page(member);
    await screen.findByRole('table', { name: 'Categories' });
    expect(screen.queryByRole('button', { name: 'Add' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^(Edit|Delete)/ })).not.toBeInTheDocument();
  });

  it('needs a whole number for the order, and Cancel closes without saving', async () => {
    const api = mockApi({ [`GET ${FIN}/expense-options`]: options });
    page();
    const card = (await screen.findByRole('table', { name: 'Categories' })).closest('.MuiPaper-root') as HTMLElement;
    await userEvent.click(within(card).getByRole('button', { name: 'Add' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Label'), 'Snacks');
    await userEvent.type(within(dialog).getByLabelText('Key'), 'snacks');
    const order = within(dialog).getByLabelText('Order');
    await userEvent.clear(order);
    await userEvent.type(order, '1.5');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Use a whole number.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${M('expense-options')}`)).toHaveLength(0);
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${FIN}/expense-options`]: { status: 500, body: { error: 'Options are not answering.' } } });
    page();
    expect(await screen.findByText('Options are not answering.')).toBeInTheDocument();
  });
});
