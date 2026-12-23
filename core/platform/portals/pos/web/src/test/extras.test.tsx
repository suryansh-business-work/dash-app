import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { vi } from 'vitest';
import { Devices, deviceSchema } from '../Devices.tsx';
import { Poster } from '../Poster.tsx';
import { ReportPage } from '../Report.tsx';
import { API, click, dialog, list, M, open, pick, press, record, rules, type } from './fixtures.tsx';

const row = (key: string, name: string, total: number) => ({ key, name, bills: 2, qty: 3, total });
const report = {
  bills: 2, takings: 900, discounts: 10, tax: 40, refunded: 0, voided: 1, average: 450, visitors: { bills: 2, customers: 1, walkIns: 1 },
  byDay: [row('2026-12-22', '', 900)], byHour: [row('10', '', 900)], byStaff: [row('st1', 'Carl', 900)], byItem: [row('i1', 'Tea', 600)], byPayment: [row('cash', 'cash', 900)],
};
const outlets = { [`GET ${M}/outlets`]: list(record('o1', { name: 'Main street' })), [`GET ${M}/registers`]: list(record('r1', { name: 'Till 1' })) };

describe('devices', () => {
  it('check the pairing form', () => {
    expect(checkForm(deviceSchema, { name: '', kind: '', register: '' }).errors).toEqual({ name: 'Name the device so you know it again.', kind: 'Choose what the device does.' });
  });

  it('are paired with a code shown once, and revoked', async () => {
    const devices = list(record('d1', { name: 'Front tablet', status: 'paired', seenAt: '2026-12-22T10:00:00Z' }), record('d2', { name: 'Old phone', status: 'revoked' }), record('d3', { name: 'New', status: 'waiting' }));
    const { api } = open(Devices, 'devices', { ...outlets, [`GET ${M}/devices`]: devices, [`POST ${API}/devices`]: { id: 'd9', code: '12345678' }, [`POST ${API}/devices/d1/revoke`]: {} });
    await press('Pair a device');
    type(/^Name/, 'Back tablet');
    await pick(/^Register/, 'Till 1');
    await pick(/^Kitchen station/, 'Drinks');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Get the code' }));
    expect(await screen.findByText('12345678')).toBeInTheDocument();
    expect(api.to(`POST ${API}/devices`)[0]!.body).toEqual({ name: 'Back tablet', kind: 'counter', register: 'r1', station: 'drinks' });
    // The code shows in an alert on the page; its own Close hides it.
    const shown = (await screen.findByText('12345678')).closest<HTMLElement>('[role="alert"]')!;
    fireEvent.click(within(shown).getByRole('button', { name: /close/i }));
    await waitFor(() => expect(screen.queryByText('12345678')).toBeNull());
    expect(screen.getAllByRole('button', { name: 'Revoke' })).toHaveLength(2);
    fireEvent.click(screen.getAllByRole('button', { name: 'Revoke' })[0]!);
    await waitFor(() => expect(api.to(`POST ${API}/devices/d1/revoke`)).toHaveLength(1));
    expect(screen.getAllByText('Never seen').length).toBe(2);
  });

  it('are listed to a member, who cannot pair or revoke, and an empty list says so', async () => {
    open(Devices, 'devices', { [`GET ${M}/devices`]: list(record('d1', { name: 'Front tablet', status: 'paired' })) }, 'member');
    expect(await screen.findByText('Front tablet')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Pair a device' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Revoke' })).toBeNull();
  });

  it('say when none is paired', async () => {
    open(Devices, 'devices', { [`GET ${M}/devices`]: list() });
    expect(await screen.findByText('No device is paired yet.')).toBeInTheDocument();
  });
});

describe('the report', () => {
  it('shows the totals and every table, and asks again for another outlet', async () => {
    const { api } = open(ReportPage, 'report', { ...outlets, [`GET ${API}/report`]: report });
    expect(await screen.findByText(/2 bills · takings/)).toBeInTheDocument();
    expect(screen.getByText('1 known customers and 1 walk-ins', { exact: false })).toBeInTheDocument();
    expect(screen.getAllByText('(none)').length).toBeGreaterThan(0);
    expect(screen.getByRole('link', { name: 'Download by item as CSV' }).getAttribute('href')).toContain('report.csv?');
    expect(screen.getByRole('link', { name: 'Download by item as CSV' }).getAttribute('href')).toContain('&by=item');
    type(/^From/, '2026-12-01');
    type(/^To/, '2026-12-20');
    await pick(/^Outlet/, 'Main street');
    await waitFor(() => expect(api.to(`GET ${API}/report`).some((c) => c.query.get('outlet') === 'o1' && c.query.get('from') === '2026-12-01')).toBe(true));
  });
});

describe('the poster', () => {
  it('carries the shop name and the link, and prints', async () => {
    vi.spyOn(window, 'print').mockImplementation(() => undefined);
    open(Poster, 'poster', { [`GET ${API}/settings`]: { ...rules, orderLink: 'https://cafe.example/order' } });
    expect(await screen.findByText('Scan to order or book')).toBeInTheDocument();
    expect(screen.getByLabelText('QR code of https://cafe.example/order')).toBeInTheDocument();
    click('Print');
    expect(window.print).toHaveBeenCalled();
  });

  it('asks for a link first', async () => {
    open(Poster, 'poster', { [`GET ${API}/settings`]: { ...rules, orderLink: '' } });
    expect(await screen.findByText(/Set the link of your order/)).toBeInTheDocument();
  });
});
