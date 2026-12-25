import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import { definition, owner } from '../fixtures.ts';
import { ADMIN, CHAT, message, overview, thread } from './fakes.ts';
import { TeamChat } from './TeamChat.tsx';

const SEND = `POST ${CHAT}/threads/c-1/messages`;
const page = (messages = [message()]) => ({ thread: thread(), messages, pinned: [], more: false, marks: [] });
const open = async (messages = [message()]) => {
  const api = mockApi({
    [`GET ${CHAT}`]: overview(), [`GET ${CHAT}/calls`]: { items: [], ice: [] }, [`POST ${CHAT}/threads/c-1/read`]: { read: true }, [`POST ${CHAT}/received`]: {},
    [`GET ${CHAT}/threads/c-1/messages`]: page(messages), [SEND]: message({ id: 'm9' }),
    [`POST ${ADMIN}/places/search`]: { items: [{ placeId: 'p1', name: 'Hazratganj', line: 'Lucknow' }] },
    [`POST ${ADMIN}/places/details`]: { placeId: 'p1', lat: 26.85, lng: 80.95, line1: 'Hazratganj', line2: '', landmark: '', city: 'Lucknow', state: '', postalCode: '', country: '' },
  });
  renderPage(<TeamChat title="Team chat" />, { definition, session: owner });
  await userEvent.click(await screen.findByRole('button', { name: /# sales/ }));
  await screen.findByRole('list', { name: 'Messages' });
  return api;
};
const dialog = async () => {
  await userEvent.click(screen.getByRole('button', { name: 'Place' }));
  return within(await screen.findByRole('dialog', { name: 'Send a place' }));
};
const locate = (value: unknown) => Object.defineProperty(navigator, 'geolocation', { configurable: true, value });

beforeEach(() => { stubEventSource(); });

describe('a place in team chat', () => {
  it('is found by its name and sent, also as an answer', async () => {
    const api = await open();
    await userEvent.click(await screen.findByRole('button', { name: 'Reply' }));
    const box = await dialog();
    expect(box.getByRole('button', { name: 'Send the place' })).toBeDisabled();
    await userEvent.type(box.getByRole('textbox', { name: 'Find the place' }), 'Hazrat{Enter}');
    await userEvent.click(await box.findByRole('button', { name: 'Hazratganj, Lucknow' }));
    expect(await box.findByRole('link', { name: 'Check it on the map' })).toHaveAttribute('href', expect.stringContaining('mlat=26.85&mlon=80.95'));
    expect(box.getByRole('textbox', { name: 'Name of the place' })).toHaveValue('Hazratganj, Lucknow');
    await userEvent.click(box.getByRole('button', { name: 'Send the place' }));
    await waitFor(() => expect(api.to(SEND)[0]?.body).toEqual({ text: '', replyTo: 'm1', place: { lat: 26.85, lng: 80.95, label: 'Hazratganj, Lucknow' } }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.queryByText(/^Answering/)).not.toBeInTheDocument();
  });

  it('is where the person is now, only when they ask and the browser says so', async () => {
    const asked: Array<[(p: unknown) => void, () => void]> = [];
    locate(undefined);
    const api = await open();
    const box = await dialog();
    await userEvent.click(box.getByRole('button', { name: 'Where I am now' }));
    expect(await screen.findByText(/This browser cannot tell/)).toBeInTheDocument();
    locate({ getCurrentPosition: (ok: never, no: never) => asked.push([ok, no]) });
    await userEvent.click(box.getByRole('button', { name: 'Where I am now' }));
    act(() => asked[0]![1]());
    expect(await screen.findByText(/We could not find where you are/)).toBeInTheDocument();
    await userEvent.click(box.getByRole('button', { name: 'Where I am now' }));
    act(() => asked[1]![0]({ coords: { latitude: 1.23456789, longitude: -2 } }));
    await userEvent.click(box.getByRole('button', { name: 'Send the place' }));
    await waitFor(() => expect(api.to(SEND)[0]?.body).toEqual({ text: '', replyTo: null, place: { lat: 1.234568, lng: -2, label: '' } }));
  });

  it('shows with a link to a map, with or without a name', async () => {
    await open([message({ text: '', place: { lat: 26.85, lng: 80.95, label: 'Head office' } }), message({ id: 'm2', text: '', place: { lat: 1, lng: 2, label: '' } }), message({ id: 'm3', text: 'Which?', replyTo: 'm2' })]);
    expect(await screen.findByText('Head office')).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'Open the map' })[0]).toHaveAttribute('href', expect.stringContaining('openstreetmap.org/?mlat=26.85&mlon=80.95'));
    expect(screen.getByText('A place on the map')).toBeInTheDocument();
    expect(screen.getByText('Asha: Place: on the map')).toBeInTheDocument();
    await userEvent.click(screen.getAllByRole('button', { name: 'Reply' })[0]!);
    await userEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    expect(screen.getByText('Answering: Place: Head office')).toBeInTheDocument();
  });
});
