import type { PortalDefinition, Session } from '@dashapp/platform-ui';
import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import portal from '../../portal.json';
import { RatesDialog } from './RatesDialog.tsx';
import { ShipmentsPage } from './ShipmentsPage.tsx';
import type { Connection } from './types.ts';

const LIST = 'GET /api/o/acme/m/shipments';
const post = (what: string) => `POST /api/o/acme/shipments/s1/${what}`;
const definition = portal as unknown as PortalDefinition;
const pageOf = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 25 });
const parcel = (more: Record<string, unknown> = {}) =>
  record(
    {
      order: 'A-1', status: 'booked', statusText: 'Booked', courier: 'Quick', awb: 'AWB1', trackingUrl: 'https://track.example/AWB1', labelUrl: 'https://files.example/l.pdf', requestedBy: 'Ecomm', provider: 'Shiprocket',
      connectionName: 'Main', weightKg: 0.5, cod: 301, currency: 'INR', bookedAt: '2026-12-19T10:00:00Z', ...more,
    },
    { id: 's1' },
  );
const memberSession = sessionAs('integrations', 'member');
const show = (session?: Session) => renderPage(<ShipmentsPage title="Parcels" />, { definition, session });
const drawer = () => within(screen.getByRole('dialog', { name: /Parcel of/ }));
const open = async () => userEvent.click(await screen.findByText('A-1'));

describe('Parcels', () => {
  it('shows a parcel and asks the courier where it is', async () => {
    const steps = [{ at: '2026-12-20T09:00:00Z', text: 'Picked up', place: 'Pune' }, { at: '', text: 'Handed over', place: '' }];
    const api = mockApi({ [LIST]: pageOf([parcel({ error: 'No pickup yet' })]), [post('track')]: { status: 'picked-up', statusText: 'PICKED UP', error: '', steps }, [post('label')]: { labelUrl: 'https://files.example/2.pdf' } });
    show();
    await open();
    expect(drawer().getByText('Quick · AWB1')).toBeInTheDocument();
    expect(drawer().getByText('No pickup yet')).toBeInTheDocument();
    expect(drawer().getByText(/301/)).toBeInTheDocument();
    expect(drawer().getByText('To the customer')).toBeInTheDocument();
    expect(drawer().getByRole('link', { name: 'Open' })).toHaveAttribute('href', 'https://track.example/AWB1');
    const before = api.to(LIST).length;
    await userEvent.click(drawer().getByRole('button', { name: 'Where is it now' }));
    expect(await drawer().findByText('Picked up', { selector: '.MuiChip-label' })).toBeInTheDocument();
    expect(drawer().getByText(/· Picked up · Pune/)).toBeInTheDocument();
    expect(drawer().getByText('Handed over')).toBeInTheDocument();
    expect(drawer().queryByText('No pickup yet')).not.toBeInTheDocument();
    expect(drawer().queryByRole('button', { name: 'Call it back' })).not.toBeInTheDocument();
    await waitFor(() => expect(api.to(LIST).length).toBeGreaterThan(before));
    await userEvent.click(drawer().getByRole('button', { name: 'Get the label' }));
    await waitFor(() => expect(drawer().getByRole('link', { name: 'Open the label' })).toHaveAttribute('href', 'https://files.example/2.pdf'));
    await userEvent.click(drawer().getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('calls a parcel back after asking, and says why it could not', async () => {
    const api = mockApi({ [LIST]: pageOf([parcel({ cod: 0, direction: 'return' })]), [post('cancel')]: { status: 400, body: { error: 'The courier already has the parcel.' } } });
    show();
    await open();
    expect(drawer().getByText('Nothing, it is paid')).toBeInTheDocument();
    expect(drawer().getByText('Back from the customer')).toBeInTheDocument();
    const back = async (answer: string) => {
      await userEvent.click(drawer().getByRole('button', { name: 'Call it back' }));
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Call back the parcel of A-1?' })).getByRole('button', { name: answer }));
      await screen.findByRole('dialog', { name: /Parcel of/ });
    };
    await back('Leave it');
    expect(api.to(post('cancel'))).toHaveLength(0);
    await back('Call it back');
    expect(await drawer().findByText('The courier already has the parcel.')).toBeInTheDocument();
    api.set(post('cancel'), { status: 'cancelled', statusText: 'Cancelled' });
    await back('Call it back');
    await waitFor(() => expect(drawer().queryByRole('button', { name: 'Call it back' })).not.toBeInTheDocument());
    expect(drawer().queryByRole('button', { name: 'Where is it now' })).not.toBeInTheDocument();
  });

  it('offers nothing to members, and only calling back while no courier has taken it', async () => {
    mockApi({ [LIST]: pageOf([parcel()]) });
    const { unmount } = show(memberSession);
    await open();
    expect(drawer().queryByRole('button', { name: 'Where is it now' })).not.toBeInTheDocument();
    unmount();
    mockApi({ [LIST]: pageOf([parcel({ status: 'created', awb: null, courier: null, trackingUrl: null, labelUrl: null, weightKg: null })]) });
    const second = show();
    expect(await screen.findByText('Waits for a courier')).toBeInTheDocument();
    await open();
    expect(drawer().getByRole('button', { name: 'Call it back' })).toBeInTheDocument();
    expect(drawer().queryByRole('button', { name: 'Get the label' })).not.toBeInTheDocument();
    second.unmount();
    mockApi({ [LIST]: pageOf([parcel({ status: 'strange' })]) });
    show();
    expect(await screen.findByText('strange')).toBeInTheDocument();
  });
});

describe('What a parcel costs', () => {
  const RATES = 'POST /api/o/acme/connections/c1/rates';
  const rate = (more: object) => ({ courier: '7', name: 'Quick', price: 62.5, days: 2, cod: true, recommended: true, ...more });
  const answer = { currency: 'INR', fromPostcode: '400001', toPostcode: '411001', rates: [rate({}), rate({ courier: '3', name: 'Slow', price: 40, days: 1, recommended: false }), rate({ courier: '4', name: 'Vague', days: null, recommended: false })] };

  it('asks for a postcode and a weight, and lists the carriers', async () => {
    const api = mockApi({ [RATES]: answer });
    renderPage(<RatesDialog org="acme" connection={{ id: 'c1', name: 'Main' } as Connection} onClose={() => undefined} />);
    const ask = screen.getByRole('button', { name: 'Ask carriers' });
    await userEvent.clear(screen.getByLabelText('Weight in kg'));
    await userEvent.click(ask);
    expect(await screen.findByText('Enter the postcode it goes to.')).toBeInTheDocument();
    expect(screen.getByText('Enter a weight above 0.')).toBeInTheDocument();
    expect(api.to(RATES)).toHaveLength(0);
    await userEvent.type(screen.getByLabelText('To postcode'), '411001');
    await userEvent.type(screen.getByLabelText('Weight in kg'), '2');
    await userEvent.type(screen.getByLabelText('To collect at the door'), '100');
    await userEvent.click(ask);
    expect(await screen.findByText('Quick · 2 days')).toBeInTheDocument();
    expect(screen.getByText('Slow · 1 day')).toBeInTheDocument();
    expect(screen.getByText('Vague')).toBeInTheDocument();
    expect(screen.getAllByText('Recommended')).toHaveLength(1);
    expect(screen.getAllByText('₹62.50')[0]).toBeInTheDocument();
    expect(api.to(RATES)[0]?.body).toEqual({ toPostcode: '411001', weightKg: '2', cod: '100' });
    api.set(RATES, { ...answer, rates: [] });
    await userEvent.clear(screen.getByLabelText('To collect at the door'));
    await userEvent.click(ask);
    expect(await screen.findByText('No carrier goes from 400001 to 411001 with this parcel.')).toBeInTheDocument();
    expect(api.to(RATES)[1]?.body).toEqual({ toPostcode: '411001', weightKg: '2', cod: '' });
    api.set(RATES, { status: 400, body: { error: 'Give the postcode it goes to.' } });
    await userEvent.click(ask);
    expect(await screen.findByText('Give the postcode it goes to.')).toBeInTheDocument();
  });
});
