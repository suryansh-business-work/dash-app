import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { CodeWay, CodeWays, MyAddress, MyAddresses } from './api.ts';
import { ADMIN, definition, owner } from './fixtures.ts';
import { mapLink, MyAddressBook, MyData, SignInCodes } from './OwnSettings.tsx';

const ME = `${ADMIN}/members/owner%40acme.com`;
const draw = (ui: React.ReactElement) => renderPage(ui, { definition, session: owner });
const dialog = () => within(screen.getByRole('dialog'));

// ---- Sign-in codes ----

const way = (extra: Partial<CodeWay> = {}): CodeWay => ({ channel: 'email', label: 'Email', address: 'owner@acme.com', on: true, usable: true, canToggle: false, canVerify: false, note: 'The email address you sign in with.', ...extra });
const whatsapp = (extra: Partial<CodeWay> = {}) => way({ channel: 'whatsapp', label: 'WhatsApp', address: '+91 98765 43210', on: false, usable: false, canToggle: false, canVerify: true, note: 'Confirm that this number is yours to use it.', ...extra });
const sms = way({ channel: 'sms', label: 'SMS', address: '', on: false, usable: false, canToggle: false, canVerify: false, note: '' });
const ways = (check: CodeWays['check'] = null, channels: CodeWay[] = [way(), whatsapp(), sms]): CodeWays => ({ email: 'owner@acme.com', channels, check });
const CODES = `${ME}/code-channels`;

describe('Where the sign-in codes go', () => {
  it('shows the ways with what each one needs', async () => {
    mockApi({ [`GET ${CODES}`]: ways() });
    draw(<SignInCodes email="owner@acme.com" />);
    expect(await screen.findByText('Where your sign-in codes go')).toBeInTheDocument();
    expect(screen.getByText('The email address you sign in with.')).toBeInTheDocument();
    expect(screen.getByLabelText(/^Email/)).toBeDisabled();
    expect(screen.getByLabelText(/^WhatsApp/)).toBeDisabled();
    expect(screen.getByText('Confirm that this number is yours to use it.')).toBeInTheDocument();
  });

  it('asks for a code to confirm a number, and checks again', async () => {
    const api = mockApi({ [`GET ${CODES}`]: ways(), [`POST ${CODES}/verify`]: ways({ status: 'sent', channel: 'whatsapp', page: 'https://codes.example/p/1' }) });
    draw(<SignInCodes email="owner@acme.com" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Confirm my WhatsApp number' }));
    expect(await screen.findByRole('link', { name: 'this page' })).toHaveAttribute('href', 'https://codes.example/p/1');
    expect(api.to(`POST ${CODES}/verify`)[0]?.body).toEqual({ channel: 'whatsapp' });
    api.set(`GET ${CODES}`, ways({ status: 'verified', channel: 'whatsapp' }, [way({ canToggle: false }), whatsapp({ on: true, usable: true, canToggle: true, canVerify: false, note: '' }), sms]));
    await userEvent.click(screen.getByRole('button', { name: 'Check again' }));
    expect(await screen.findByText('This number is confirmed. Codes can go there now.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Check again' })).not.toBeInTheDocument();
    expect(screen.getByLabelText(/^WhatsApp/)).toBeChecked();
  });

  it('turns a way on and off, and says why it cannot', async () => {
    const on = [way({ canToggle: true }), whatsapp({ on: false, usable: true, canToggle: true, canVerify: false, note: '' }), sms];
    const api = mockApi({
      [`GET ${CODES}`]: ways(null, on),
      [`PUT ${CODES}`]: ways(null, [way({ canToggle: true }), whatsapp({ on: true, usable: true, canToggle: true, canVerify: false, note: '' }), sms]),
    });
    draw(<SignInCodes email="owner@acme.com" />);
    await userEvent.click(await screen.findByLabelText(/^WhatsApp/));
    await waitFor(() => expect(screen.getByLabelText(/^WhatsApp/)).toBeChecked());
    expect(api.to(`PUT ${CODES}`)[0]?.body).toEqual({ channel: 'whatsapp', enabled: true });
    api.set(`PUT ${CODES}`, { status: 422, body: { error: 'Keep one way on, or you could not get a code. Turn on another one first.' } });
    await userEvent.click(screen.getByLabelText(/^Email/));
    expect(await screen.findByText('Keep one way on, or you could not get a code. Turn on another one first.')).toBeInTheDocument();
  });

  it('tells how a code went wrong, and waits for one on its way', async () => {
    const api = mockApi({ [`GET ${CODES}`]: ways({ status: 'failed', channel: 'whatsapp', error: 'WhatsApp is paused.' }) });
    const first = draw(<SignInCodes email="owner@acme.com" />);
    expect(await screen.findByText('WhatsApp is paused.')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${CODES}`, ways({ status: 'expired', channel: 'whatsapp' }));
    const second = draw(<SignInCodes email="owner@acme.com" />);
    expect(await screen.findByText('The code did not work. Ask for a new one.')).toBeInTheDocument();
    second.unmount();
    api.set(`GET ${CODES}`, ways({ status: 'queued', channel: 'whatsapp' }));
    const third = draw(<SignInCodes email="owner@acme.com" />);
    expect(await screen.findByText(/The code is on its way/)).toBeInTheDocument();
    third.unmount();
    api.set(`GET ${CODES}`, ways({ status: 'sent', channel: 'whatsapp' }));
    draw(<SignInCodes email="owner@acme.com" />);
    expect(await screen.findByText(/the page it came with/)).toBeInTheDocument();
  });

  it('shows a failed load and tries again', async () => {
    const api = mockApi({ [`GET ${CODES}`]: { status: 500, body: { error: 'Codes are down' } } });
    draw(<SignInCodes email="owner@acme.com" />);
    expect(await screen.findByText('Codes are down')).toBeInTheDocument();
    api.set(`GET ${CODES}`, ways());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Where your sign-in codes go')).toBeInTheDocument();
  });
});

// ---- Addresses ----

const home: MyAddress = {
  id: 'a1', label: 'Home', name: 'Olga', phone: '+91 98765 43210', line1: '12 Park Road', line2: 'Flat 4', landmark: 'Near the temple', city: 'Lucknow', state: 'UP', postalCode: '226001', country: 'India',
  lat: 26.85, lng: 80.95, placeId: '', isDefault: true,
};
const work: MyAddress = { ...home, id: 'a2', label: 'Work', name: '', phone: '', line2: '', landmark: '', state: '', postalCode: '', country: '', lat: null, lng: null, isDefault: false };
const book = (items: MyAddress[], most = 20): MyAddresses => ({ items, most });
const BOOK = `${ME}/addresses`;
const press = (name: string) => userEvent.click(dialog().getByRole('button', { name }));

afterEach(() => {
  Reflect.deleteProperty(navigator, 'geolocation');
});

describe('The address book', () => {
  it('lists the addresses, the one offered first, and the pin', async () => {
    mockApi({ [`GET ${BOOK}`]: book([home, work]) });
    draw(<MyAddressBook email="owner@acme.com" />);
    expect(await screen.findByText('Offered first')).toBeInTheDocument();
    expect(screen.getByText('Olga · +91 98765 43210')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Pin 26.85, 80.95' })).toHaveAttribute('href', mapLink(26.85, 80.95));
    expect(screen.queryByRole('button', { name: 'Offer Home first' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Offer Work first' })).toBeInTheDocument();
  });

  it('adds an address, with the rules under the fields', async () => {
    const api = mockApi({ [`GET ${BOOK}`]: book([]), [`POST ${BOOK}`]: { status: 201, body: book([work]) } });
    draw(<MyAddressBook email="owner@acme.com" />);
    expect(await screen.findByText('You have no addresses yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add an address' }));
    await press('Save address');
    expect(await dialog().findByText('Write the house and street.')).toBeInTheDocument();
    expect(dialog().getByText('Write the city.')).toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText('House and street'), '12 Park Road');
    await userEvent.type(dialog().getByLabelText('City'), 'Lucknow');
    await userEvent.type(dialog().getByLabelText('Phone of that person (optional)'), 'ring me');
    await userEvent.type(dialog().getByLabelText('Postal code (optional)'), '!');
    await userEvent.type(dialog().getByLabelText('Pin: latitude (optional)'), '95');
    await userEvent.type(dialog().getByLabelText('Pin: longitude (optional)'), '200');
    await userEvent.type(dialog().getByLabelText('Name of the address'), 'x');
    await press('Save address');
    expect(await dialog().findByText('Write the number with its country code, like +91 98765 43210')).toBeInTheDocument();
    expect(dialog().getByText('Use 2 to 12 letters or digits, like 226001 or SW1A 1AA.')).toBeInTheDocument();
    expect(dialog().getByText('Latitude is a number from -90 to 90.')).toBeInTheDocument();
    expect(dialog().getByText('Longitude is a number from -180 to 180.')).toBeInTheDocument();
    expect(api.to(`POST ${BOOK}`)).toHaveLength(0);
    for (const label of ['Phone of that person (optional)', 'Postal code (optional)', 'Pin: latitude (optional)', 'Pin: longitude (optional)']) await userEvent.clear(dialog().getByLabelText(label));
    await userEvent.type(dialog().getByLabelText('Pin: latitude (optional)'), '26.85');
    await press('Save address');
    expect(await dialog().findByText('Give both the latitude and the longitude, or neither.')).toBeInTheDocument();
    await userEvent.clear(dialog().getByLabelText('Pin: latitude (optional)'));
    await press('Save address');
    expect(await screen.findByText('Address added.')).toBeInTheDocument();
    expect(api.to(`POST ${BOOK}`)[0]?.body).toMatchObject({ label: 'x', line1: '12 Park Road', city: 'Lucknow', lat: null, lng: null, isDefault: false });
    expect(await screen.findByText('Work')).toBeInTheDocument();
  });

  it('puts the pin where the person is, or says it cannot', async () => {
    const api = mockApi({ [`GET ${BOOK}`]: book([work]), [`PUT ${BOOK}/a2`]: book([{ ...work, lat: 26.85, lng: 80.95 }]) });
    draw(<MyAddressBook email="owner@acme.com" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Change Work' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Pin on a map' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Use where I am now' }));
    expect(await screen.findByText('This browser cannot tell where you are. Type the pin yourself.')).toBeInTheDocument();
    const places: Array<[(p: { coords: { latitude: number; longitude: number } }) => void, () => void]> = [];
    Object.defineProperty(navigator, 'geolocation', { configurable: true, value: { getCurrentPosition: (ok: never, no: never) => places.push([ok, no]) } });
    await userEvent.click(dialog().getByRole('button', { name: 'Use where I am now' }));
    places[0]![1]();
    expect(await screen.findByText('We could not find where you are. Allow the location, or type the pin yourself.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Use where I am now' }));
    places[1]![0]({ coords: { latitude: 26.85, longitude: 80.95 } });
    expect(await dialog().findByRole('link', { name: 'See the pin on a map' })).toHaveAttribute('href', mapLink(26.85, 80.95));
    expect(dialog().getByLabelText('Pin: latitude (optional)')).toHaveValue('26.850000');
    await press('Save address');
    expect(await screen.findByText('Address saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${BOOK}/a2`)[0]?.body).toMatchObject({ lat: 26.85, lng: 80.95 });
  });

  it('finds a place and fills the address and the pin from it', async () => {
    const SEARCH = `POST ${ADMIN}/places/search`;
    const DETAILS = `POST ${ADMIN}/places/details`;
    const api = mockApi({
      [`GET ${BOOK}`]: book([]),
      [SEARCH]: { items: [{ placeId: 'p1', name: 'Hazratganj', line: 'Lucknow, India' }, { placeId: 'p2', name: 'Chowk', line: '' }] },
      [DETAILS]: { placeId: 'p1', lat: 26.85, lng: 80.95, line1: 'Hazratganj', line2: '', landmark: '', city: 'Lucknow', state: 'UP', postalCode: '226001', country: 'India' },
      [`POST ${BOOK}`]: { status: 201, body: book([home]) },
    });
    draw(<MyAddressBook email="owner@acme.com" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Add an address' }));
    await userEvent.type(dialog().getByLabelText('Find the place'), 'Hazrat{Enter}');
    expect(await dialog().findByRole('button', { name: 'Chowk' })).toBeInTheDocument();
    expect(api.to(SEARCH)[0]?.body).toEqual({ q: 'Hazrat' });
    await userEvent.click(dialog().getByRole('button', { name: 'Hazratganj, Lucknow, India' }));
    await waitFor(() => expect(dialog().getByLabelText('City')).toHaveValue('Lucknow'));
    expect(dialog().getByLabelText('House and street')).toHaveValue('Hazratganj');
    expect(dialog().getByLabelText('Pin: latitude (optional)')).toHaveValue('26.85');
    expect(dialog().queryByRole('button', { name: 'Chowk' })).not.toBeInTheDocument();
    await press('Save address');
    expect(await screen.findByText('Address added.')).toBeInTheDocument();
    expect(api.to(`POST ${BOOK}`)[0]?.body).toMatchObject({ placeId: 'p1', lat: 26.85, lng: 80.95, postalCode: '226001' });
  });

  it('says when no place was found or the places service fails', async () => {
    const SEARCH = `POST ${ADMIN}/places/search`;
    const api = mockApi({ [`GET ${BOOK}`]: book([]), [SEARCH]: { items: [] } });
    draw(<MyAddressBook email="owner@acme.com" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Add an address' }));
    await userEvent.type(dialog().getByLabelText('Find the place'), 'nowhere');
    await userEvent.click(dialog().getByRole('button', { name: 'Search' }));
    expect(await dialog().findByText('No place found. Try other words.')).toBeInTheDocument();
    api.set(SEARCH, { status: 502, body: { error: 'The provider could not be reached. Try again in a moment.' } });
    await userEvent.click(dialog().getByRole('button', { name: 'Search' }));
    expect(await screen.findByText('The provider could not be reached. Try again in a moment.')).toBeInTheDocument();
  });

  it('closes the form of an address without saving it', async () => {
    const api = mockApi({ [`GET ${BOOK}`]: book([]) });
    draw(<MyAddressBook email="owner@acme.com" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Add an address' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${BOOK}`)).toHaveLength(0);
  });

  it('shows the pin of an address that has one when it is changed', async () => {
    mockApi({ [`GET ${BOOK}`]: book([home]) });
    draw(<MyAddressBook email="owner@acme.com" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Change Home' }));
    expect(dialog().getByLabelText('Pin: latitude (optional)')).toHaveValue('26.85');
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('changes the one offered first, and deletes after asking', async () => {
    const api = mockApi({
      [`GET ${BOOK}`]: book([home, work]),
      [`POST ${BOOK}/a2/default`]: book([{ ...work, isDefault: true }, { ...home, isDefault: false }]),
      [`DELETE ${BOOK}/a1`]: book([{ ...work, isDefault: true }]),
    });
    draw(<MyAddressBook email="owner@acme.com" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Offer Work first' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Offer Home first' })).toBeInTheDocument());
    expect(api.to(`POST ${BOOK}/a2/default`)).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'Delete Home' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${BOOK}/a1`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Delete Home' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Delete Home' })).not.toBeInTheDocument());
    expect(api.to(`DELETE ${BOOK}/a1`)).toHaveLength(1);
  });

  it('says why an action failed, stops at the most, and shows a failed load', async () => {
    const api = mockApi({ [`GET ${BOOK}`]: book([work], 1), [`POST ${BOOK}/a2/default`]: { status: 404, body: { error: 'This address was not found.' } } });
    const first = draw(<MyAddressBook email="owner@acme.com" />);
    expect(await screen.findByText('You can keep 1 addresses. Delete one you do not use to add another.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add an address' })).toBeDisabled();
    first.unmount();
    api.set(`GET ${BOOK}`, book([home, work]));
    draw(<MyAddressBook email="owner@acme.com" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Offer Work first' }));
    expect(await screen.findByText('This address was not found.')).toBeInTheDocument();
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${BOOK}`]: { status: 500, body: { error: 'Addresses are down' } } });
    draw(<MyAddressBook email="owner@acme.com" />);
    expect(await screen.findByText('Addresses are down')).toBeInTheDocument();
  });
});

// ---- My data ----

describe('Download my data', () => {
  it('saves the file the server makes', async () => {
    const files: Blob[] = [];
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (b: Blob) => { files.push(b); return 'blob:x'; }, revokeObjectURL: vi.fn() }));
    const names: string[] = [];
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) { names.push(this.download); });
    mockApi({ [`GET ${ME}/export`]: new Response('{"about":"x"}', { headers: { 'content-type': 'application/json' } }) });
    draw(<MyData email="owner@acme.com" />);
    await userEvent.click(screen.getByRole('button', { name: 'Download my data' }));
    await waitFor(() => expect(names).toEqual(['my-data-acme.json']));
    expect(await files[0]!.text()).toBe('{"about":"x"}');
    click.mockRestore();
  });
});
