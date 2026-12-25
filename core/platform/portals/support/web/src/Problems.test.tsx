import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { agent, API, definition, lastQuery, M, rows, settings, T, ticket } from './fixtures.ts';
import { Problems } from './Problems.tsx';

const report = record(
  { reportNo: 'RPT-000001', reporter: 'Asha', email: 'asha@example.com', category: 'Bug', message: 'The map does not load.', platform: 'android', deviceModel: 'Pixel 8', status: 'open', screenshots: [{ id: 'f1', name: 'map.png', mime: 'image/png', size: 10 }] },
  { id: 'p1', version: 4 },
);
const list = () => renderPage(<Problems title="Reported problems" />, { definition, session: agent });
const detail = () => renderPage(<Problems title="Reported problems" />, { definition, session: agent, path: '/o/acme?problem=p1' });

describe('Reported problems', () => {
  it('lists open reports', async () => {
    const api = mockApi({ [T('problems')]: rows([report]) });
    list();
    expect(await screen.findByText('RPT-000001')).toBeInTheDocument();
    expect(screen.getByText('Android')).toBeInTheDocument();
    expect(lastQuery(api, 'problems').filters).toEqual([{ field: 'status', op: 'eq', value: 'open' }]);
  });

  it('takes a report down with the categories and length from Settings', async () => {
    const api = mockApi({
      [T('problems')]: rows([]),
      [`GET ${API}/settings`]: settings,
      [`POST ${API}/problems`]: { problem: report },
      [`GET ${M('problems')}/p1`]: report,
    });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'Report a problem' }));
    const dialog = screen.getByRole('dialog');
    expect(await within(dialog).findByText("What's going on?")).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('What happened'), 'Broken');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send report' }));
    expect(await within(dialog).findByText('Say who reported it')).toBeInTheDocument();
    expect(within(dialog).getByText('Pick a category')).toBeInTheDocument();
    expect(within(dialog).getByText('Please write at least 10 characters')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByLabelText('Category'));
    expect(screen.queryByRole('option', { name: 'Old' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: 'Bug' }));
    await userEvent.type(within(dialog).getByLabelText('Reporter'), 'Asha');
    await userEvent.type(within(dialog).getByLabelText('What happened'), ' map on the home screen');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send report' }));
    expect(await screen.findByText('RPT-000001 · Bug')).toBeInTheDocument();
    expect(api.to(`POST ${API}/problems`)[0]?.body).toEqual({ reporter: 'Asha', email: '', category: 'BUG', message: 'Broken map on the home screen', platform: 'web' });
  });

  it('shows the report, its screenshots and moves its status with the version', async () => {
    const api = mockApi({
      [`GET ${M('problems')}/p1`]: report,
      [`PUT ${M('problems')}/p1`]: record({ ...report.values, status: 'resolved' }, { id: 'p1', version: 5 }),
    });
    detail();
    expect(await screen.findByText('The map does not load.')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'map.png' })).toHaveAttribute('src', '/api/o/acme/files/f1');
    expect(screen.getByText('Pixel 8')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Status'));
    await userEvent.click(screen.getByRole('option', { name: 'Resolved' }));
    await waitFor(() => expect(api.to(`PUT ${M('problems')}/p1`)).toHaveLength(1));
    const body = api.to(`PUT ${M('problems')}/p1`)[0]?.body as { values: Record<string, unknown>; version: number };
    expect(body.version).toBe(4);
    expect(body.values.status).toBe('resolved');
  });

  it('opens a follow-up ticket and links it', async () => {
    const api = mockApi({
      [`GET ${M('problems')}/p1`]: report,
      [`POST ${API}/tickets`]: { ticket },
      [`PUT ${M('problems')}/p1`]: record({ ...report.values, status: 'in-review', ticket: 't1' }, { id: 'p1', version: 5 }),
    });
    detail();
    await userEvent.click(await screen.findByRole('button', { name: 'Open a ticket' }));
    expect(await screen.findByText('Followed up as a ticket.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/tickets`)[0]?.body).toMatchObject({ subject: 'RPT-000001 Bug', customer: 'Asha', category: 'bug', channel: 'app', description: 'The map does not load.' });
    expect((api.to(`PUT ${M('problems')}/p1`)[0]?.body as { values: Record<string, unknown> }).values).toMatchObject({ ticket: 't1', status: 'in-review' });
  });

  it('shows a report that failed to load', async () => {
    mockApi({ [`GET ${M('problems')}/p1`]: { status: 404, body: { error: 'This record does not exist.' } } });
    detail();
    expect(await screen.findByText('This record does not exist.')).toBeInTheDocument();
  });

  it('shows a bare report in the list, searches, and opens it from the row', async () => {
    const bare = record({ reporter: 'Kiran', message: 'Odd', platform: 'fax', status: 'open' }, { id: 'p2' });
    const api = mockApi({ [T('problems')]: rows([bare]), [`GET ${M('problems')}/p2`]: bare });
    list();
    const row = await screen.findByLabelText('Open Kiran');
    expect(within(row).getAllByText('—')).toHaveLength(2);
    fireEvent.change(screen.getByLabelText('Reporter, message or report number'), { target: { value: 'odd' } });
    await waitFor(() => expect(lastQuery(api, 'problems').q).toBe('odd'));
    await userEvent.click(within(screen.getByLabelText('Open Kiran')).getByText('Odd'));
    expect(await screen.findByText('Report · Problem')).toBeInTheDocument();
    expect(screen.getByText('No screenshots.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '← All reports' }));
    expect(await screen.findByLabelText('Open Kiran')).toBeInTheDocument();
  });

  it('shows when the list cannot be loaded', async () => {
    mockApi({ [T('problems')]: { status: 500, body: { error: 'Reports are down' } } });
    list();
    expect(await screen.findByText('Reports are down')).toBeInTheDocument();
  });

  it('still checks a report when the settings are missing, and closes on Cancel', async () => {
    const api = mockApi({ [T('problems')]: rows([]), [`GET ${API}/settings`]: { status: 500, body: { error: 'Settings are down' } } });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'Report a problem' }));
    let dialog = screen.getByRole('dialog');
    expect(await within(dialog).findByText('Settings are down')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Send report' })).toBeDisabled();
    fireEvent.change(within(dialog).getByLabelText('Email'), { target: { value: 'not-an-email' } });
    fireEvent.change(within(dialog).getByLabelText('What happened'), { target: { value: 'Short' } });
    fireEvent.submit(within(dialog).getByLabelText('Reporter').closest('form')!);
    expect(await within(dialog).findByText('Please write at least 10 characters')).toBeInTheDocument();
    expect(within(dialog).getByText('Enter a valid email address')).toBeInTheDocument();
    expect(api.to(`POST ${API}/problems`)).toHaveLength(0);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Report a problem' }));
    dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByLabelText('Platform'));
    await userEvent.click(await screen.findByRole('option', { name: 'iOS' }));
    expect(within(dialog).getByText('iOS')).toBeInTheDocument();
  });

  it('follows up a bare emailed report, after a refused first try', async () => {
    const bare = record({ reporter: 'Kiran', message: 'Odd', platform: 'email', status: 'resolved', screenshots: [{ id: 'f9' }, 'junk'] }, { id: 'p1', version: 2 });
    let tries = 0;
    const api = mockApi({
      [`GET ${M('problems')}/p1`]: bare,
      [`POST ${API}/tickets`]: () => (++tries === 1 ? { status: 503, body: { error: 'Tickets are down' } } : { ticket }),
      [`PUT ${M('problems')}/p1`]: record({ ...bare.values, ticket: 't1' }, { id: 'p1', version: 3 }),
    });
    detail();
    expect(await screen.findByRole('img', { name: 'Screenshot' })).toHaveAttribute('src', '/api/o/acme/files/f9');
    expect(screen.getAllByText('Email')).toHaveLength(2); // the email label and the platform
    expect(screen.getAllByText('—').length).toBeGreaterThan(0);
    await userEvent.click(screen.getByRole('button', { name: 'Open a ticket' }));
    expect(await screen.findByText('Tickets are down')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Open a ticket' }));
    expect(await screen.findByText('Followed up as a ticket.')).toBeInTheDocument();
    expect(screen.queryByText('Tickets are down')).not.toBeInTheDocument();
    expect(api.to(`POST ${API}/tickets`)[1]?.body).toMatchObject({ subject: 'Reported problem', channel: 'email', category: 'other', email: '', phone: '' });
    expect((api.to(`PUT ${M('problems')}/p1`)[0]?.body as { values: Record<string, unknown> }).values).toMatchObject({ ticket: 't1', status: 'resolved' });
  });
});
