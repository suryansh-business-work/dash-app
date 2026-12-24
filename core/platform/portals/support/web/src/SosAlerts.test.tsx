import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { agent, API, definition, lastQuery, M, page, rows, stubEvents, stubSound, T } from './fixtures.ts';
import { SosAlerts, SosBanner } from './SosAlerts.tsx';

const alert = record(
  { alertNo: 'SOS-1', name: 'Asha', phone: '+91 98000 00000', email: 'asha@example.com', message: 'The door is locked', place: 'Hall 2', latitude: 26.8, longitude: 80.9, cameFrom: 'web', status: 'open' },
  { id: 'a1' },
);
const as = (values: Record<string, unknown>) => ({ ...alert, values: { ...alert.values, ...values } });
const OPEN = `GET ${M('sos-alerts')}`;
const ONE = `GET ${M('sos-alerts')}/a1`;
const CUSTOMER = { [`GET ${API}/customer`]: { items: [], orders: [] } };
const show = (path = '/o/acme') => renderPage(<SosAlerts title="Urgent alerts" />, { session: agent, definition, path });
const banner = () => renderPage(<SosBanner />, { session: agent });

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('The banner of waiting alerts', () => {
  it('rings until someone takes the alert, or stops the sound here', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const send = stubEvents();
    const sound = stubSound();
    const api = mockApi({ [OPEN]: page([]) });
    banner();
    await waitFor(() => expect(api.to(OPEN)).toHaveLength(1));
    expect(api.to(OPEN)[0]?.query.get('f.status')).toBe('open');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    api.set(OPEN, page([alert]));
    send('support.sos', { id: 'a1', alertNo: 'SOS-1', name: 'Asha', status: 'open' });
    expect(await screen.findByText('Asha needs urgent help.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open' })).toHaveAttribute('href', '/o/acme/sos?alert=a1');
    await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
    expect(sound.count).toBeGreaterThanOrEqual(2);
    fireEvent.click(screen.getByRole('button', { name: 'Stop the sound' }));
    const heard = sound.count;
    await act(async () => { await vi.advanceTimersByTimeAsync(6100); });
    expect(sound.count).toBe(heard);
    expect(screen.queryByRole('button', { name: 'Stop the sound' })).not.toBeInTheDocument();
    api.set(OPEN, page([alert, record({ name: 'Ravi', status: 'open' }, { id: 'a2' })]));
    send('support.sos', { id: 'a2', status: 'open' });
    expect(await screen.findByText('2 people need urgent help.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open' })).toHaveAttribute('href', '/o/acme/sos');
    await waitFor(() => expect(sound.count).toBeGreaterThan(heard));
    api.set(OPEN, page([]));
    send('support.sos', { id: 'a1', status: 'acknowledged' });
    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
  });
});

describe('Urgent alerts', () => {
  it('lists them, filters by status and opens one', async () => {
    const api = mockApi({ [T('sos-alerts')]: rows([alert, as({ status: 'acknowledged', acknowledgedBy: 'agent@acme.com' })]), [ONE]: alert, ...CUSTOMER });
    show();
    const table = within(await screen.findByRole('table', { name: 'Urgent alerts' }));
    expect(await table.findByText('Nobody yet')).toBeInTheDocument();
    expect(table.getByText('agent@acme.com')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Status'));
    await userEvent.click(await screen.findByRole('option', { name: 'Resolved' }));
    await waitFor(() => expect(JSON.stringify(lastQuery(api, 'sos-alerts'))).toContain('resolved'));
    await userEvent.click((await screen.findAllByText('SOS-1'))[0]!);
    expect(await screen.findByRole('heading', { name: 'SOS-1 · Asha' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '← All urgent alerts' }));
    expect(await screen.findByRole('button', { name: 'Log an alert' })).toBeInTheDocument();
  });

  it('logs one from a call', async () => {
    const LOG = `POST ${API}/sos`;
    const api = mockApi({ [T('sos-alerts')]: rows([]), [LOG]: { status: 201, body: { alert } }, [ONE]: alert, ...CUSTOMER });
    show();
    expect(await screen.findByText('No urgent alerts. Good.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Log an alert' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Log an alert' }));
    const dialog = within(screen.getByRole('dialog'));
    await userEvent.click(dialog.getByRole('button', { name: 'Raise the alert' }));
    expect(await dialog.findByText('Enter a phone number, so we can reach you')).toBeInTheDocument();
    for (const [label, value] of [['Name', 'Asha'], ['Phone', '+91 98000 00000'], ['Where they are', 'Hall 2'], ['What happened', 'Locked in']] as const) {
      fireEvent.change(dialog.getByLabelText(label), { target: { value } });
    }
    await userEvent.click(dialog.getByRole('button', { name: 'Raise the alert' }));
    expect(await screen.findByRole('heading', { name: 'SOS-1 · Asha' })).toBeInTheDocument();
    expect(api.to(LOG)[0]?.body).toEqual({ name: 'Asha', phone: '+91 98000 00000', email: '', place: 'Hall 2', message: 'Locked in', photos: [] });
  });

  it('is taken, and resolved with how it ended', async () => {
    const api = mockApi({
      [ONE]: alert,
      [`POST ${API}/sos/a1/acknowledge`]: { status: 409, body: { error: 'A colleague took it already' } },
      [`POST ${API}/sos/a1/resolve`]: { alert: as({ status: 'resolved', acknowledgedBy: 'agent@acme.com', resolvedBy: 'agent@acme.com', resolvedAt: '2026-12-10T11:00:00Z', resolution: 'Security opened the door' }) },
      ...CUSTOMER,
    });
    show('/o/acme?alert=a1');
    await screen.findByRole('heading', { name: 'SOS-1 · Asha' });
    expect(screen.getByRole('link', { name: '+91 98000 00000' })).toHaveAttribute('href', 'tel:+919800000000');
    expect(screen.getByRole('link', { name: 'asha@example.com' })).toHaveAttribute('href', 'mailto:asha@example.com');
    expect(screen.getByRole('link', { name: 'Show on a map' })).toHaveAttribute('href', 'https://www.openstreetmap.org/?mlat=26.8&mlon=80.9#map=17/26.8/80.9');
    expect(screen.getByText('Help page')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Take it' }));
    expect(await screen.findByText('A colleague took it already')).toBeInTheDocument();
    api.set(`POST ${API}/sos/a1/acknowledge`, { alert: as({ status: 'acknowledged', acknowledgedBy: 'agent@acme.com' }) });
    await userEvent.click(screen.getByRole('button', { name: 'Take it' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Take it' })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Resolve' }));
    const dialog = within(screen.getByRole('dialog'));
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Resolve' }));
    const again = within(screen.getByRole('dialog'));
    await userEvent.click(again.getByRole('button', { name: 'Resolve' }));
    expect(await again.findByText('Write how it ended')).toBeInTheDocument();
    fireEvent.change(again.getByLabelText('How it ended'), { target: { value: ' Security opened the door ' } });
    await userEvent.click(again.getByRole('button', { name: 'Resolve' }));
    expect(await screen.findByText('Security opened the door')).toBeInTheDocument();
    expect(api.to(`POST ${API}/sos/a1/resolve`)[0]?.body).toEqual({ resolution: 'Security opened the door' });
    expect(screen.queryByRole('button', { name: 'Resolve' })).not.toBeInTheDocument();
  });

  it('becomes a ticket, and follows what a colleague does', async () => {
    const send = stubEvents();
    const bare = record({ status: 'open', cameFrom: 'agent', place: 'Gate 4' }, { id: 'a1' });
    const api = mockApi({ [ONE]: bare, [`POST ${API}/sos/a1/ticket`]: { alert: { ...bare, values: { ...bare.values, ticket: 't9' } } }, ...CUSTOMER });
    show('/o/acme?alert=a1');
    expect(await screen.findByText('No message.')).toBeInTheDocument();
    expect(screen.getByText('Gate 4')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Make a ticket' }));
    expect(await screen.findByRole('link', { name: 'Open the ticket' })).toHaveAttribute('href', '/o/acme/tickets?ticket=t9');
    api.set(ONE, { ...bare, values: { status: 'resolved', resolution: 'All safe' } });
    send('record', { module: 'sos-alerts', id: 'a2', action: 'updated' });
    send('record', { module: 'sos-alerts', id: 'a1', action: 'updated' });
    expect(await screen.findByText('All safe')).toBeInTheDocument();
    expect(screen.getByText('Not known')).toBeInTheDocument();
  });

  it('shows a map without words, and an alert that cannot be loaded', async () => {
    const api = mockApi({ [ONE]: { status: 500, body: { error: 'Alerts are down' } }, ...CUSTOMER });
    show('/o/acme?alert=a1');
    expect(await screen.findByText('Alerts are down')).toBeInTheDocument();
    api.set(ONE, as({ place: null }));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('link', { name: 'Show on a map' })).toBeInTheDocument();
    expect(screen.queryByText(/Hall 2/)).not.toBeInTheDocument();
  });
});
