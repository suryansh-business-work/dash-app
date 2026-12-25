import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { CRM, definition, member, pick } from '../../fixtures.ts';
import { autoMap, type ImportField, ImportPage, mappedRows, missingRequired } from './ImportPage.tsx';

const fields: ImportField[] = [
  { key: 'name', label: 'Name', required: true, aliases: ['business name', 'lead'] },
  { key: 'phone', label: 'Phone', required: false, aliases: ['mobile', 'contact number'] },
  { key: 'email', label: 'Email', required: false, aliases: ['e-mail'] },
  { key: 'city', label: 'City', required: false, aliases: [] },
  { key: 'company', label: 'Company', required: false, aliases: [] },
  { key: 'contactName', label: 'Contact name', required: false, aliases: [] },
  { key: 'leadType', label: 'Lead type', required: false, aliases: ['type'] },
];
const sheet = { sheet: 'Sheet1', headers: ['Business Name', 'Mobile', 'Notes'], rows: [['Blue Cafe', '9876543210', 'hi'], ['Red Cafe', '', '']], total: 2, truncated: false };
const base = { [`GET ${CRM}/leads/import-fields`]: { fields, maxRows: 2000 } };

describe('import helpers', () => {
  it('matches headers by key, label or alias, each field once', () => {
    expect(autoMap(['Business Name', 'MOBILE', 'name', 'E-mail', ''], fields)).toEqual({ 0: 'name', 1: 'phone', 3: 'email' });
    expect(missingRequired({ 1: 'phone' }, fields)).toEqual(['Name']);
    expect(missingRequired({ 0: 'name' }, fields)).toEqual([]);
    expect(mappedRows(sheet, { 0: 'name', 1: 'phone' })).toEqual([{ name: 'Blue Cafe', phone: '9876543210' }, { name: 'Red Cafe', phone: '' }]);
  });
});

describe('Import page', () => {
  it('offers the template and the exports, reads a file, matches columns and shows row errors', async () => {
    const api = mockApi({
      ...base,
      'POST /api/o/acme/sheets/inspect': sheet,
      [`POST ${CRM}/leads/import`]: { inserted: 1, failed: 1, errors: [{ row: 3, message: 'Phone: Enter a valid phone number.' }], ids: ['l1'] },
    });
    renderPage(<ImportPage title="Import" />, { session: member, definition });
    expect(await screen.findByRole('link', { name: 'Download template' })).toHaveAttribute('href', `${CRM}/leads/import-template`);
    expect(screen.getByRole('link', { name: 'Export leads to Excel' })).toHaveAttribute('href', `${CRM}/leads/export?format=xlsx`);
    expect(screen.getByRole('link', { name: 'Export as CSV' })).toHaveAttribute('href', `${CRM}/leads/export?format=csv`);
    await userEvent.upload(screen.getByLabelText('Lead file'), new File(['x'], 'leads.xlsx'));
    const table = await screen.findByRole('table', { name: 'Column matches' });
    expect(screen.getByText('2 rows in “Sheet1”.')).toBeInTheDocument();
    await pick('Field for Business Name', 'Skip this column', table);
    expect(screen.getByText('Match a column to Name first.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Import 2 rows' })).toBeDisabled();
    await pick('Field for Business Name', 'Name *', table);
    await userEvent.click(screen.getByRole('button', { name: 'Import 2 rows' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/leads/import`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/leads/import`)[0]!.body).toEqual({ rows: [{ name: 'Blue Cafe', phone: '9876543210' }, { name: 'Red Cafe', phone: '' }], firstRow: 2 });
    expect(await screen.findByText('Imported 1 leads. 1 rows failed.')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Row errors' })).getByText('Phone: Enter a valid phone number.')).toBeInTheDocument();
  });

  it('changes the records that are here', async () => {
    const api = mockApi({ ...base, 'POST /api/o/acme/sheets/inspect': sheet, [`POST ${CRM}/leads/import`]: { inserted: 0, updated: 2, failed: 0, errors: [], ids: [] } });
    renderPage(<ImportPage title="Import" />, { session: member, definition });
    await userEvent.upload(await screen.findByLabelText('Lead file'), new File(['x'], 'leads.xlsx'));
    const table = await screen.findByRole('table', { name: 'Column matches' });
    await pick('Field for Business Name', 'Skip this column', table);
    await pick('What to do', 'Change the ones that are here');
    expect(screen.getByText('Found by phone, email or website. Empty cells change nothing.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Import 2 rows' }));
    expect(await screen.findByText('Imported 0 leads. 2 changed. 0 rows failed.')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/leads/import`)[0]!.body).toMatchObject({ mode: 'update' });
  });

  it('takes in companies, contacts and deals the same way', async () => {
    const api = mockApi({
      ...base, [`GET ${CRM}/import/deals`]: { fields: fields.slice(0, 2), maxRows: 2000 }, 'POST /api/o/acme/sheets/inspect': sheet,
      [`POST ${CRM}/import/deals`]: { inserted: 2, failed: 0, errors: [], ids: ['d1', 'd2'] },
    });
    renderPage(<ImportPage title="Import" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('tab', { name: 'Deals' }));
    expect(await screen.findByRole('link', { name: 'Download template' })).toHaveAttribute('href', `${CRM}/import/deals/template`);
    expect(screen.queryByRole('link', { name: 'Export as CSV' })).not.toBeInTheDocument();
    await userEvent.upload(screen.getByLabelText('File'), new File(['x'], 'deals.csv'));
    await userEvent.click(await screen.findByRole('button', { name: 'Import 2 rows' }));
    expect(await screen.findByText('Imported 2 deals. 0 rows failed.')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/import/deals`)).toHaveLength(1);
  });

  it('refuses a file that is not a spreadsheet and shows a read error', async () => {
    mockApi({ ...base, 'POST /api/o/acme/sheets/inspect': { status: 400, body: { error: 'Bad file', fields: { file: 'The file is not a spreadsheet.' } } } });
    renderPage(<ImportPage title="Import" />, { session: member, definition });
    const input = await screen.findByLabelText('Lead file');
    await userEvent.upload(input, new File(['x'], 'leads.pdf'), { applyAccept: false });
    expect(await screen.findByText('Use an .xlsx, .xls or .csv file.')).toBeInTheDocument();
    await userEvent.upload(input, new File(['x'], 'leads.csv'));
    expect(await screen.findByText('The file is not a spreadsheet.')).toBeInTheDocument();
  });

  it('fills leads with AI, lets the person fix the grid and creates them', async () => {
    const api = mockApi({
      ...base,
      [`POST ${CRM}/leads/parse`]: { records: [{ name: 'Blue Cafe', city: 'Pune' }, { name: 'Junk' }] },
      [`POST ${CRM}/leads/import`]: { inserted: 1, failed: 0, errors: [], ids: ['l1'] },
    });
    renderPage(<ImportPage title="Import" />, { session: member, definition, path: '/?selectedtab=ai' });
    const read = await screen.findByRole('button', { name: 'Read with AI' });
    expect(read).toBeDisabled();
    await userEvent.type(screen.getByLabelText('Paste text'), 'Blue Cafe in Pune');
    await userEvent.click(read);
    const grid = await screen.findByRole('table', { name: 'AI rows' });
    await userEvent.type(within(grid).getByLabelText('Phone 1'), '9876543210');
    await userEvent.click(within(grid).getAllByRole('button', { name: 'Remove' })[1]!);
    await userEvent.click(screen.getByRole('button', { name: 'Create 1 leads' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/leads/import`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/leads/import`)[0]!.body).toEqual({ rows: [{ name: 'Blue Cafe', city: 'Pune', phone: '9876543210' }], firstRow: 1 });
    expect(await screen.findByText('Imported 1 leads. 0 rows failed.')).toBeInTheDocument();
  });

  it('says when the AI finds no leads', async () => {
    mockApi({ ...base, [`POST ${CRM}/leads/parse`]: { records: [] } });
    renderPage(<ImportPage title="Import" />, { session: member, definition, path: '/?selectedtab=ai' });
    await userEvent.type(await screen.findByLabelText('Paste text'), 'nothing here');
    await userEvent.click(screen.getByRole('button', { name: 'Read with AI' }));
    expect(await screen.findByText('The AI found no leads in this text.')).toBeInTheDocument();
  });
});
