import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../fixtures.ts';
import type { FoundPlace } from './api.ts';
import { ResearchPage } from './ResearchPage.tsx';

vi.setConfig({ testTimeout: 30_000 });

const AT = `${CRM}/research`;
let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => { window.removeEventListener('dashapp:notify', onToast); vi.unstubAllGlobals(); });
const toasted = (message: string) => waitFor(() => expect(toasts).toContain(message));

const place = (title: string, more: Partial<FoundPlace> = {}): FoundPlace => ({
  title, address: 'Hazratganj', category: 'Cafe', phoneNumber: '+91 90000 11111', website: 'https://blue.example', rating: 4.4, ratingCount: 120,
  url: `https://maps.google.com/?cid=${title}`, lat: 26.85, lng: 80.95, known: null, ...more,
});
const bare = (title: string, more: Partial<FoundPlace> = {}) => place(title, { address: null, category: null, phoneNumber: null, website: null, rating: null, ratingCount: null, url: null, ...more });
const saved = (id: string) => ({ saved: [{ id, name: id, status: 'new', duplicates: [] }], duplicates: [], alreadyQueued: [], refused: [] });
const decided = (outcome: string, message: string) => ({ added: 0, total: 1, outcomes: [{ id: 'c', name: 'c', outcome, message, lead: null }] });

async function open(more: Record<string, unknown> = {}) {
  const api = mockApi({ [`GET ${CRM}/places`]: { items: [{ name: 'Lucknow', lat: 26.85, lng: 80.95 }] }, ...more });
  renderPage(<ResearchPage title="Lead research" />, { session: member, definition, path: '/o/acme/research?selectedtab=map' });
  return { api, map: await screen.findByRole('application', { name: 'Map to search' }) };
}
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const click = (name: string | RegExp) => userEvent.click(button(name));
const type = (text: string) => userEvent.type(screen.getByLabelText('What to look for'), text);

describe('map search', () => {
  it('searches a circle, page by page, and says what the CRM has', async () => {
    const { api, map } = await open({
      [`POST ${AT}/places`]: { items: [place('Blue'), bare('Known', { known: { module: 'leads', id: 'l1', name: 'Known Cafe' } })], outside: 2, page: 1, more: true },
    });
    expect(button('Search here')).toBeDisabled();
    await type('cafe');
    fireEvent.click(map, { clientX: 10, clientY: 10 });
    fireEvent.change(screen.getByRole('slider'), { target: { value: 2 } });
    expect(screen.getByText('Radius: 2 km')).toBeInTheDocument();
    await click('Search here');
    expect(await screen.findByRole('status')).toHaveTextContent('2 places, 2 more lie outside');
    expect(api.to(`POST ${AT}/places`)[0]!.body).toMatchObject({ query: 'cafe', page: 1, radiusKm: 2, lat: expect.any(Number), lng: expect.any(Number) });
    const rows = within(screen.getByRole('list', { name: 'Places found' })).getAllByRole('listitem');
    expect(rows[0]).toHaveTextContent('Cafe · 4.4 ★ from 120 reviews · +91 90000 11111');
    expect(rows[1]).toHaveTextContent('Already a lead');
    expect(screen.getByRole('link', { name: 'Open Known Cafe' })).toHaveAttribute('href', '/o/acme/leads/l1');
    expect(screen.getByLabelText('Pick Known')).toBeDisabled();
    api.set(`POST ${AT}/merge`, { lead: 'l1', name: 'Known Cafe', filled: ['website', 'map link'] });
    await click('Add missing details');
    await toasted('Added to Known Cafe: website, map link.');
    expect(api.to(`POST ${AT}/merge`)[0]!.body).toEqual({ lead: 'l1', category: '', website: '', mapLink: 'https://www.google.com/maps?q=26.85,80.95', phones: [] });
    api.set(`POST ${AT}/merge`, { status: 409, body: { error: 'The lead just changed' } });
    await click('Add missing details');
    await toasted('The lead just changed');
    // A place Google knows more of fills more.
    api.set(`POST ${AT}/places`, { items: [place('Red', { known: { module: 'leads', id: 'l2', name: 'Red Cafe' } }), place('Blue')], outside: 2, page: 1, more: true });
    await click('Search here');
    await screen.findByRole('link', { name: 'Open Red Cafe' });
    api.set(`POST ${AT}/merge`, { lead: 'l2', name: 'Red Cafe', filled: ['phone'] });
    await click('Add missing details');
    await toasted('Added to Red Cafe: phone.');
    expect(api.to(`POST ${AT}/merge`).at(-1)!.body).toMatchObject({ lead: 'l2', category: 'Cafe', website: 'https://blue.example', phones: ['+91 90000 11111'] });

    // A click on a point of the map picks its place, and again lets it go.
    const pin = [...map.querySelectorAll('path.leaflet-interactive')].at(-1)!;
    fireEvent.click(pin);
    await waitFor(() => expect(screen.getByLabelText('Pick Blue')).toBeChecked());
    await userEvent.click(screen.getByLabelText('Pick Blue'));
    expect(screen.getByLabelText('Pick Blue')).not.toBeChecked();

    api.set(`POST ${AT}/places`, { items: [place('Blue'), place('Green', { ratingCount: null, known: { module: 'companies', id: 'c1', name: 'Green Co' } })], outside: 1, page: 2, more: false });
    await click('Show more');
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('3 places, 3 more lie outside'));
    expect(screen.getByText('Already a company')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Show more' })).not.toBeInTheDocument();

    api.set(`POST ${AT}/places`, { items: [], outside: 0, page: 1, more: false });
    await click('Search here');
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent(/^0 places$/));
    api.set(`POST ${AT}/places`, { status: 400, body: { error: 'Searching the map needs a web search provider: an admin connects one in Integrations.' } });
    await click('Search here');
    expect(await screen.findByText(/needs a web search provider/)).toBeInTheDocument();
  });

  it('draws an area corner by corner', async () => {
    const { api, map } = await open({ [`GET ${CRM}/places`]: { items: [] }, [`POST ${AT}/places`]: { items: [place('Blue', { rating: 4, ratingCount: null })], outside: 0, page: 1, more: false } });
    await type('gym');
    await click('Draw an area');
    await click('Draw an area');
    for (const [x, y] of [[0, 0], [50, 0], [50, 50], [0, 50]]) fireEvent.click(map, { clientX: x, clientY: y });
    await click('Undo the last corner');
    await click('Search here');
    expect(await screen.findByRole('status')).toHaveTextContent(/^1 place$/);
    expect(screen.getByText(/4 ★ from 0 reviews/)).toBeInTheDocument();
    expect((api.to(`POST ${AT}/places`)[0]!.body as { area: unknown[] }).area).toHaveLength(3);
    for (let i = 0; i < 60; i += 1) fireEvent.click(map, { clientX: i, clientY: 1 });
    await click('Search here');
    await waitFor(() => expect((api.to(`POST ${AT}/places`)[1]!.body as { area: unknown[] }).area).toHaveLength(60));
    await click('Clear the area');
    expect(button('Search here')).toBeDisabled();
  });

  it('starts from a city or from where the person is', async () => {
    const { api } = await open({ [`POST ${AT}/places`]: { items: [], outside: 0, page: 1, more: false } });
    await type('cafe');
    const me = vi.fn((_: unknown, no: (e: { code: number }) => void) => no({ code: 1 }));
    vi.stubGlobal('navigator', { ...navigator, userAgent: navigator.userAgent, geolocation: { getCurrentPosition: me } });
    await click('Where I am');
    expect(await screen.findByText(/Allow location access/)).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Go to a city'));
    await userEvent.click(await screen.findByRole('option', { name: 'Lucknow' }));
    await click('Search here');
    await waitFor(() => expect(api.to(`POST ${AT}/places`)[0]?.body).toMatchObject({ lat: 26.85, lng: 80.95, radiusKm: 5 }));
    // While an area is drawn, a city only moves the map.
    await click('Draw an area');
    await userEvent.click(screen.getByLabelText('Go to a city'));
    await userEvent.click(await screen.findByRole('option', { name: 'Lucknow' }));
    expect(button('Search here')).toBeDisabled();
  });

  it('makes leads of the picked ones and says why others are not', async () => {
    const { api, map } = await open({
      [`POST ${AT}/places`]: { items: [place('Blue'), bare('Green'), bare('Red', { website: 'https://red.example' })], outside: 0, page: 1, more: false },
      [`POST ${AT}/candidates`]: saved('c1'),
      [`POST ${AT}/approve`]: decided('added', 'Added to the CRM.'),
    });
    await type('cafe');
    fireEvent.click(map, { clientX: 10, clientY: 10 });
    await click('Search here');
    await userEvent.click(await screen.findByLabelText('Pick Blue'));
    await click('Add as leads (1)');
    let dialog = within(await screen.findByRole('dialog', { name: 'Add 1 lead' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Add' }));
    expect(await dialog.findByText('Say the city')).toBeInTheDocument();
    await userEvent.type(dialog.getByLabelText(/City/), 'Lucknow');
    await userEvent.click(dialog.getByRole('button', { name: 'Add' }));
    await toasted('1 lead added.');
    expect(api.to(`POST ${AT}/candidates`)[0]!.body).toMatchObject({ candidates: [{ name: 'Blue', city: 'Lucknow', category: 'Cafe', phones: ['+91 90000 11111'], sources: [{ kind: 'maps', text: 'Hazratganj' }] }] });
    expect(api.to(`POST ${AT}/approve`)[0]!.body).toEqual({ ids: ['c1'], allowUnqualified: true, note: '' });
    expect(screen.queryByLabelText('Pick Blue')).not.toBeInTheDocument();

    api.set(`POST ${AT}/candidates`, { ...saved(''), saved: [], refused: [{ name: 'Green', problems: ['Add a phone or a website.'] }] });
    await click('Pick all');
    expect(button('Pick none')).toBeInTheDocument();
    await click('Add as leads (2)');
    dialog = within(await screen.findByRole('dialog', { name: 'Add 2 leads' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await click('Add as leads (2)');
    dialog = within(await screen.findByRole('dialog', { name: 'Add 2 leads' }));
    await userEvent.type(dialog.getByLabelText(/City/), 'Lucknow');
    await userEvent.click(dialog.getByRole('button', { name: 'Add' }));
    expect(await screen.findByText('Green: Add a phone or a website.')).toBeInTheDocument();
    expect(api.to(`POST ${AT}/candidates`).at(-1)!.body).toMatchObject({ candidates: [{ category: 'cafe', phones: [], sources: [{ url: 'https://red.example', text: '' }] }] });
    await click('Pick none');
    expect(button('Add as leads (0)')).toBeDisabled();
  });

  it('takes one the queue has already, and says why the CRM does not', async () => {
    const { api, map } = await open({
      [`POST ${AT}/places`]: { items: [place('Blue'), place('Green')], outside: 0, page: 1, more: false },
      [`POST ${AT}/candidates`]: { ...saved(''), saved: [], alreadyQueued: [{ name: 'Blue', candidate: 'q1', queuedAs: 'Blue' }] },
      [`POST ${AT}/approve`]: decided('duplicate', 'Already in the CRM: Old Blue (phone).'),
    });
    await type('cafe');
    fireEvent.click(map, { clientX: 10, clientY: 10 });
    await click('Search here');
    for (const [name, report] of [['Blue', null], ['Green', { ...saved(''), saved: [], duplicates: [{ id: 'd1', name: 'Green', duplicates: [] }] }]] as const) {
      if (report) api.set(`POST ${AT}/candidates`, report);
      await userEvent.click(await screen.findByLabelText(`Pick ${name}`));
      await click('Add as leads (1)');
      const dialog = within(await screen.findByRole('dialog'));
      await userEvent.type(dialog.getByLabelText(/City/), 'Lucknow');
      await userEvent.click(dialog.getByRole('button', { name: 'Add' }));
      expect(await screen.findByText(`${name}: Already in the CRM: Old Blue (phone).`)).toBeInTheDocument();
      await userEvent.click(screen.getByLabelText(`Pick ${name}`));
    }
    expect(api.to(`POST ${AT}/approve`).map((c) => (c.body as { ids: string[] }).ids)).toEqual([['q1'], ['d1']]);
  });

  it('makes companies of the picked ones', async () => {
    const { api, map } = await open({
      [`POST ${AT}/places`]: { items: [place('Blue'), bare('Green')], outside: 0, page: 1, more: false },
      'POST /api/o/acme/m/companies': { id: 'n1', title: 'Blue', values: {}, version: 1 },
    });
    await type('cafe');
    fireEvent.click(map, { clientX: 10, clientY: 10 });
    await click('Search here');
    await screen.findByLabelText('Pick Blue');
    await click('Pick all');
    await click('Add as companies (2)');
    await toasted('2 companies added.');
    expect(api.to('POST /api/o/acme/m/companies').map((c) => c.body)).toEqual([
      { values: { name: 'Blue', status: 'prospect', phone: '+91 90000 11111', website: 'https://blue.example', industry: 'Cafe', notes: 'Hazratganj' } },
      { values: { name: 'Green', status: 'prospect', phone: '', website: '', industry: '', notes: '' } },
    ]);
    api.set('POST /api/o/acme/m/companies', { status: 422, body: { error: 'Enter a valid phone.' } });
    await click('Search here');
    await userEvent.click(await screen.findByLabelText('Pick Blue'));
    await click('Add as companies (1)');
    expect(await screen.findByText('Blue: Enter a valid phone.')).toBeInTheDocument();
    api.set('POST /api/o/acme/m/companies', { id: 'n1', title: 'Blue', values: {}, version: 1 });
    await click('Add as companies (1)');
    await toasted('1 company added.');
  });
});
