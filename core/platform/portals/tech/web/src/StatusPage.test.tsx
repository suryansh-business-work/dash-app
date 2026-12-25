import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { PublicStatus, StatusDesk } from './api.ts';
import { clipboard, options, TECH } from './fixtures.ts';
import { PublicPage, pageToken } from './PublicPage.tsx';
import { StatusBoard } from './PublicStatus.tsx';
import { StatusPage } from './StatusPage.tsx';

const days = [null, 100, 97, 40, 100];
const board: PublicStatus = {
  title: 'Acme status', intro: 'All our services.', acceptReports: true, acceptSubscribers: false, overall: 'partial', checkedAt: '2026-12-19T10:00:00Z',
  services: [
    { name: 'Shop', group: 'Web', description: 'Where you order', state: 'down', uptime: 99.254, days },
    { name: 'API', group: null, description: null, state: 'operational', uptime: null, days },
  ],
  open: [{ title: 'Shop is down', severity: 'sev1', status: 'identified', impact: 'You cannot order.', services: ['Shop'], startedAt: '2026-12-19T09:00:00Z', resolvedAt: null, updates: [{ status: 'identified', message: 'A disk is full.', at: '2026-12-19T09:30:00Z' }] }],
  past: [{ title: 'Slow search', severity: 'sev3', status: 'resolved', impact: null, services: null, startedAt: null, resolvedAt: '2026-12-01T09:00:00Z', updates: [] }],
  maintenance: [
    { title: 'New database', details: 'A short break.', services: ['API'], startsAt: '2026-12-24T01:00:00Z', endsAt: '2026-12-24T02:00:00Z', status: 'scheduled' },
    { title: 'New network', details: null, services: null, startsAt: '2026-12-25T01:00:00Z', endsAt: '2026-12-25T02:00:00Z', status: 'in-progress' },
  ],
};
const quietBoard: PublicStatus = { ...board, intro: '', acceptReports: false, overall: 'new-word', checkedAt: null, services: [], open: [], past: [], maintenance: [] };
const link = { url: 'https://tech.example.com/s/abc', createdAt: '2026-12-19T10:00:00Z' };
const desk: StatusDesk = {
  link, page: board, quiet: 2, subscribers: 1, canManage: true,
  open: [
    { incident: record({ title: 'Shop is down', status: 'identified' }, { id: 'i1' }), updates: board.open[0]!.updates },
    { incident: record({ title: 'Login slow', status: 'investigating' }, { id: 'i2' }), updates: [] },
  ],
};
const ana = { id: 's1', email: 'ana@example.com', confirmed: true, askedAt: '2026-12-18T10:00:00Z' };
const mock = (routes: Parameters<typeof mockApi>[0]) => mockApi({ [`GET ${TECH}/status/subscribers`]: { items: [ana, { ...ana, id: 's2', email: 'bo@example.com', confirmed: false }], confirmed: 1 }, ...routes });
const open = () => renderPage(<StatusPage title="Status page" />, options());

describe('Status page', () => {
  it('shows the address, what is open and what visitors see', async () => {
    const write = clipboard();
    mock({ [`GET ${TECH}/status`]: desk });
    open();
    expect(await screen.findByRole('link', { name: link.url })).toHaveAttribute('href', link.url);
    expect(screen.getByText(/2 open incidents are not on the page/)).toBeInTheDocument();
    const table = screen.getByRole('table', { name: 'Open incidents' });
    expect(within(table).getByText('A disk is full.')).toBeInTheDocument();
    expect(within(table).getByText('No update yet')).toBeInTheDocument();
    expect(screen.getByText(/Some services are down\. Checked/)).toBeInTheDocument();
    expect(screen.getByText('99.25% in 90 days')).toBeInTheDocument();
    expect(within(screen.getByRole('list', { name: 'Shop, day by day' })).getAllByRole('listitem').map((x) => x.textContent)).toEqual([
      '4 days ago: not checked', '3 days ago: 100%', '2 days ago: 97%', '1 days ago: 40%', 'Today: 100%',
    ]);
    await userEvent.click(screen.getByRole('button', { name: 'Copy address' }));
    expect(write).toHaveBeenCalledWith(link.url);
    expect(await screen.findByText('Copied.')).toBeInTheDocument();
  });

  it('publishes the page the first time without asking', async () => {
    const api = mock({ [`GET ${TECH}/status`]: { ...desk, link: null, quiet: 1, open: [], page: quietBoard }, [`POST ${TECH}/status/link`]: { link } });
    open();
    expect(await screen.findByText(/1 open incident is not on the page/)).toBeInTheDocument();
    expect(screen.getByText(/No monitor is on the page yet/)).toBeInTheDocument();
    expect(screen.getByText('Everything works.')).toBeInTheDocument();
    api.set(`GET ${TECH}/status`, desk);
    await userEvent.click(screen.getByRole('button', { name: 'Publish the page' }));
    expect(await screen.findByText('The status page is online.')).toBeInTheDocument();
    expect(await screen.findByRole('link', { name: link.url })).toBeInTheDocument();
  });

  it('asks before a new address and before going offline', async () => {
    const api = mock({ [`GET ${TECH}/status`]: desk, [`POST ${TECH}/status/link`]: { link }, [`DELETE ${TECH}/status/link`]: { status: 500, body: { error: 'Try later' } } });
    open();
    for (const [button, title] of [['New address', 'Give the page a new address?'], ['Take offline', 'Take the page offline?']] as const) {
      await userEvent.click(await screen.findByRole('button', { name: button }));
      await userEvent.click(within(await screen.findByRole('dialog', { name: title })).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    expect(api.to(`POST ${TECH}/status/link`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'New address' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'New address' }));
    await waitFor(() => expect(api.to(`POST ${TECH}/status/link`)).toHaveLength(1));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Take offline' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Take offline' }));
    // The message about the new address shows first.
    expect(await screen.findByText('Try later', {}, { timeout: 10_000 })).toBeInTheDocument();
  }, 30_000);

  it('lists who gets emails about incidents, and removes one after a question', async () => {
    const api = mock({ [`GET ${TECH}/status`]: desk, [`DELETE ${TECH}/status/subscribers/s1`]: null });
    open();
    expect(await screen.findByText(/1 confirmed address gets an email/)).toBeInTheDocument();
    const table = await screen.findByRole('table', { name: 'Subscribers' });
    expect(within(within(table).getByText('ana@example.com').closest('tr')!).getByText('Confirmed')).toBeInTheDocument();
    expect(within(table).getByText('Not confirmed yet')).toBeInTheDocument();
    for (const answer of ['Cancel', 'Remove']) {
      await userEvent.click(screen.getByRole('button', { name: 'Remove ana@example.com' }));
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    expect(await screen.findByText('Removed.')).toBeInTheDocument();
    expect(api.to(`DELETE ${TECH}/status/subscribers/s1`)).toHaveLength(1);
  });

  it('lets a member read and copy only', async () => {
    const api = mock({ [`GET ${TECH}/status`]: { ...desk, canManage: false } });
    const first = open();
    expect(await screen.findByRole('button', { name: 'Copy address' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Take offline' })).not.toBeInTheDocument();
    expect(screen.queryByRole('table', { name: 'Subscribers' })).not.toBeInTheDocument();
    expect(api.to(`GET ${TECH}/status/subscribers`)).toHaveLength(0);
    first.unmount();
    api.set(`GET ${TECH}/status`, { ...desk, link: null, quiet: 0, subscribers: 2, canManage: false });
    open();
    expect(await screen.findByText(/An owner or admin can publish it/)).toBeInTheDocument();
    expect(screen.getByText(/2 confirmed addresses get an email/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Publish the page' })).not.toBeInTheDocument();
  });
});

describe('The public page', () => {
  const PATH = '/api/t/abc';
  const org = { name: 'Acme Corp', logo: 'https://files.example.com/logo.png' };

  it('reads its token from the address', () => {
    expect(pageToken('/s/abc_D-1')).toBe('abc_D-1');
    expect(pageToken('/o/acme')).toBeNull();
  });

  it('shows the board and takes a report', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { kind: 'status', org, page: board }, [`POST ${PATH}`]: { status: 422, body: { error: 'Check the form.', fields: { service: 'Choose one of the services.' } } } });
    const { container } = render(<PublicPage token="abc" />);
    expect(await screen.findByRole('heading', { name: 'Acme status', level: 1 })).toBeInTheDocument();
    expect(container.querySelector('img')).toHaveAttribute('src', org.logo);
    expect(screen.getByText('A disk is full.', { exact: false })).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Your email (optional)'), 'nobody');
    await userEvent.click(screen.getByRole('button', { name: 'Send report' }));
    expect(await screen.findByText('Say what is wrong in one line, at most 150 characters.')).toBeInTheDocument();
    expect(screen.getByText('Enter an email address like name@example.com.')).toBeInTheDocument();
    expect(api.to(`POST ${PATH}`)).toHaveLength(0);
    await userEvent.clear(screen.getByLabelText('Your email (optional)'));
    await userEvent.type(screen.getByLabelText(/What went wrong/), 'Cannot pay');
    await userEvent.click(screen.getByLabelText('Where'));
    await userEvent.click(await screen.findByRole('option', { name: 'Shop' }));
    await userEvent.click(screen.getByRole('button', { name: 'Send report' }));
    expect(await screen.findByText('Choose one of the services.')).toBeInTheDocument();
    api.set('POST /api/tech/status/abc/screenshots', { id: 'f1' });
    await userEvent.upload(screen.getByLabelText('Choose pictures'), new File(['x'], 'cart.png', { type: 'image/png' }));
    expect(await screen.findByText('cart.png')).toBeInTheDocument();
    api.set(`POST ${PATH}`, { saved: true });
    await userEvent.click(screen.getByRole('button', { name: 'Send report' }));
    expect(await screen.findByText('Thank you. The team has your report.')).toBeInTheDocument();
    expect(api.to(`POST ${PATH}`)[1]?.body).toEqual({ summary: 'Cannot pay', details: '', email: '', service: 'Shop', website: '', screenshots: ['f1'] });
  });

  it('gives a report a number, and shows by it how the report stands', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { kind: 'status', org, page: { ...quietBoard, acceptReports: true } }, [`POST ${PATH}`]: { saved: true, number: 'PR-ABCD-EFGH-JKLM' } });
    window.history.replaceState(null, '', '/s/abc?report=PR-ABCD');
    render(<PublicPage token="abc" />);
    await userEvent.type(await screen.findByLabelText(/What went wrong/), 'Cannot pay');
    await userEvent.click(screen.getByRole('button', { name: 'Send report' }));
    expect(await screen.findByText('PR-ABCD-EFGH-JKLM')).toBeInTheDocument();
    const field = screen.getByLabelText('Number of your report');
    expect(field).toHaveValue('PR-ABCD');
    const show = () => userEvent.click(screen.getByRole('button', { name: 'Show how it stands' }));
    await show();
    expect(await screen.findByText('It looks like PR-ABCD-EFGH-JKLM.')).toBeInTheDocument();
    await userEvent.clear(field);
    await userEvent.type(field, 'pr-abcd-efgh-jklm');
    const found = { number: 'PR-ABCD-EFGH-JKLM', summary: 'Cannot pay', status: 'investigating', said: null, reportedAt: '2026-12-19T10:00:00Z', changedAt: '2026-12-19T11:00:00Z' };
    api.set(`POST ${PATH}`, found);
    await show();
    expect(await screen.findByText(/We are looking into it/)).toBeInTheDocument();
    api.set(`POST ${PATH}`, { ...found, status: 'resolved', said: 'The card reader is back.' });
    await show();
    expect(await screen.findByText(/It is solved. The card reader is back/)).toBeInTheDocument();
    expect(api.to(`POST ${PATH}`)[1]?.body).toEqual({ step: 'look-up', number: 'PR-ABCD-EFGH-JKLM' });
    window.history.replaceState(null, '', '/');
  });

  it('says when a report did not go out', async () => {
    mockApi({ [`GET ${PATH}`]: { org: { ...org, logo: null }, page: { ...quietBoard, acceptReports: true } } });
    render(<PublicPage token="abc" />);
    await userEvent.type(await screen.findByLabelText(/What went wrong/), 'Cannot pay');
    expect(screen.queryByLabelText('Where')).not.toBeInTheDocument();
    const answer = globalThis.fetch;
    globalThis.fetch = () => Promise.reject(new Error('Offline'));
    await userEvent.click(screen.getByRole('button', { name: 'Send report' }));
    await waitFor(() => expect(screen.getAllByRole('alert')).toHaveLength(2));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Send report' })).toBeEnabled());
    globalThis.fetch = answer;
  });

  it('offers no form when reports are off', async () => {
    mockApi({ [`GET ${PATH}`]: { org: { ...org, logo: null }, page: quietBoard } });
    render(<PublicPage token="abc" />);
    expect(await screen.findByText('Everything works.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Send report' })).not.toBeInTheDocument();
  });

  it('says when there is no page, or it cannot be opened now', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { status: 404, body: { error: 'Gone' } } });
    const first = render(<PublicPage token="abc" />);
    expect(await screen.findByText('There is no page at this address.')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${PATH}`, { status: 500, body: { error: 'Down' } });
    render(<PublicPage token="abc" />);
    expect(await screen.findByText(/could not be opened/)).toBeInTheDocument();
  });

  it('takes an address for the emails about incidents', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { kind: 'status', org, page: { ...quietBoard, acceptSubscribers: true } }, [`POST ${PATH}`]: { sent: true } });
    render(<PublicPage token="abc" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Send me emails' }));
    expect(await screen.findByText('Enter an email address like name@example.com.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Your email address/), 'ana@example.com');
    await userEvent.click(screen.getByRole('button', { name: 'Send me emails' }));
    expect(await screen.findByText(/emails start once you confirm the address/)).toBeInTheDocument();
    expect(api.to(`POST ${PATH}`)[0]?.body).toEqual({ step: 'subscribe', email: 'ana@example.com', website: '' });
  });

  it('confirms an address from its email, and stops the emails', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { kind: 'status-mail', org, page: { state: 'waiting', email: 'ana@example.com' } }, [`POST ${PATH}`]: { state: 'confirmed' } });
    const first = render(<PublicPage token="abc" />);
    expect(await screen.findByText(/once you confirm it/)).toHaveTextContent('ana@example.com gets');
    await userEvent.click(screen.getByRole('button', { name: 'Yes, send me emails' }));
    expect(await screen.findByRole('button', { name: 'Stop the emails' })).toBeEnabled();
    api.set(`POST ${PATH}`, { state: 'gone' });
    await userEvent.click(screen.getByRole('button', { name: 'Stop the emails' }));
    expect(await screen.findByText(/gets no emails any more/)).toBeInTheDocument();
    expect(api.to(`POST ${PATH}`).map((c) => c.body)).toEqual([{ get: true }, { get: false }]);
    first.unmount();
    api.set(`GET ${PATH}`, { kind: 'status-mail', org, page: { state: 'new-word', email: '' } });
    render(<PublicPage token="abc" />);
    expect(await screen.findByText(/gets no emails any more/)).toHaveTextContent('This address');
  });

  it('names every overall state', () => {
    for (const [overall, text] of [['operational', 'Everything works.'], ['degraded', 'Some services have trouble.'], ['down', 'Our services are down.'], ['maintenance', 'Planned work is going on.']] as const) {
      const { unmount } = renderPage(<StatusBoard page={{ ...quietBoard, overall }} />, options());
      expect(screen.getByText(text)).toBeInTheDocument();
      unmount();
    }
  });
});
