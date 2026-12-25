import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { LedgerNames, Options } from './api.ts';
import { admin, definition, FIN } from './fixtures.ts';
import { LedgerDialog } from './LedgerDialogs.tsx';
import { LinkedRecord } from './Related.tsx';

const type = (key: string, label: string) => ({ kind: 'related-type', key, label, active: true, sortOrder: 1, id: null, builtIn: true });
const options: Options = { 'related-type': [type('DEAL', 'Deal'), type('EVENT', 'Event')] };
const names: LedgerNames = { related: [{ type: 'DEAL', name: 'New shop', count: 2, net: 700 }, { type: 'DEAL', name: 'New depot', count: 1, net: 90 }, { type: 'EVENT', name: 'Expo', count: 1, net: 90 }], vendors: [], people: [] };
const deal = { record: 'deal:d1', name: 'New shop', detail: 'Asha Stores', count: 2, net: 700 };
const fair = { record: 'deal:d2', name: 'New fair', detail: '', count: 0, net: 0 };
const entry = record({ description: 'Cab', date: '2026-12-02', category: 'TRANSPORT', amount: 100, paymentMethod: 'UPI', relatedType: 'DEAL', relatedTo: 'New shop', relatedRecord: 'deal:d1' }, { id: 'l1', version: 4 });
const R = `${FIN}/ledger/records`;
const page = (r = entry) => renderPage(<LedgerDialog entry={r} options={options} names={names} onClose={() => undefined} onDone={() => undefined} />, { session: admin, definition });
const field = () => screen.findByRole('combobox', { name: 'Which one' });

describe('RelatedField', () => {
  it('finds records while the person types, and links the one that is picked', async () => {
    const api = mockApi({ [`GET ${R}`]: { records: [deal, fair] }, [`PUT ${FIN}/ledger/l1`]: { record: entry } });
    page();
    expect(await screen.findByText('Deal in the CRM. 2 expenses so far, ₹700.00')).toBeInTheDocument();
    await userEvent.clear(await field());
    expect(screen.queryByText(/^Deal in the CRM/)).not.toBeInTheDocument();
    await userEvent.type(await field(), 'New');
    const all = await screen.findAllByRole('option');
    expect(all.map((o) => o.textContent)).toEqual(['New shop, Asha Stores', 'New fair', 'New depot']);
    await waitFor(() => expect(api.to(`GET ${R}`).at(-1)?.query.get('q')).toBe('New'));
    await userEvent.click(screen.getByRole('option', { name: 'New fair' }));
    expect(await field()).toHaveValue('New fair');
    expect(screen.getByText('Deal in the CRM. 0 expenses so far, ₹0.00')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${FIN}/ledger/l1`)[0]?.body).toMatchObject({ relatedType: 'DEAL', relatedTo: 'New fair', relatedRecord: 'deal:d2' }));
  }, 40_000);

  it('takes a typed name, and forgets the record when the type changes', async () => {
    const api = mockApi({ [`GET ${R}`]: { records: [deal] }, [`PUT ${FIN}/ledger/l1`]: { record: entry } });
    page();
    await screen.findByText(/^Deal in the CRM/);
    await userEvent.click(screen.getByLabelText('Spent on a'));
    await userEvent.click(await screen.findByRole('option', { name: 'Event' }));
    await userEvent.clear(await field());
    await userEvent.type(await field(), 'Fair{Enter}');
    expect(await field()).toHaveValue('Fair');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${FIN}/ledger/l1`)[0]?.body).toMatchObject({ relatedType: 'EVENT', relatedTo: 'Fair', relatedRecord: '' }));
  }, 40_000);

  it('offers every name in use before a type is chosen', async () => {
    mockApi({});
    page(record({ description: 'Cab' }, { id: 'l1' }));
    await userEvent.click(screen.getByRole('button', { name: 'What it was spent on' }));
    await userEvent.click(await field());
    expect(await screen.findAllByRole('option')).toHaveLength(3);
    await userEvent.type(await field(), '{Escape}{Escape}');
  });
});

describe('LinkedRecord', () => {
  it('says what it is and what was spent on it', async () => {
    mockApi({ [`GET ${R}`]: { records: [{ ...deal, count: 1 }] } });
    const { container } = renderPage(<LinkedRecord type="DEAL" record="deal:d1" />, { session: admin, definition });
    expect(await within(container).findByText('1 expense so far, ₹700.00')).toBeInTheDocument();
    expect(within(container).getByText('Asha Stores')).toBeInTheDocument();
  });

  it('still names the kind of a record that is gone', async () => {
    mockApi({ [`GET ${R}`]: { records: [] } });
    const { container } = renderPage(<LinkedRecord type="PROJECT" record="project:p1" />, { session: admin, definition });
    expect(await within(container).findByText('Project in the Client portal')).toBeInTheDocument();
  });
});
