import { getContrastRatio } from '@mui/material/styles';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { COLOURS } from '../events/EventForm.tsx';
import { EventsPage } from '../events/EventsPage.tsx';
import { API, click, event, open, pick, plan, press, type } from './fixtures.tsx';
import { card, eventFacts, events, GET, mine, POST, visit } from './visit.tsx';

const PUT = `PUT ${API}/events/e1`;
const photo = { url: 'https://images.pexels.com/1.jpeg', thumb: 'https://images.pexels.com/1s.jpeg', title: 'Mats', author: 'Ann', source: 'Pexels' };
const edit = (change: Parameters<typeof plan>[0] = {}, values: Record<string, unknown> = {}) => open(EventsPage, 'events/e1/edit', {
  [`GET ${API}/events/e1`]: event(values, { plan: plan(change) }), [PUT]: event(), [`POST ${API}/photos`]: { photos: [photo, { ...photo, url: 'https://images.pexels.com/2.jpeg', title: '', author: '' }] },
  [`POST ${API}/photos/take`]: { file: { id: 'f9', name: 'Mats.jpeg', mime: 'image/jpeg', size: 9 }, credit: 'Ann, Pexels' },
}).api;
const saved = async (api: ReturnType<typeof edit>) => { click('Save changes'); await waitFor(() => expect(api.to(PUT)).toHaveLength(1)); return (api.to(PUT)[0]!.body as { plan: Record<string, unknown> }).plan; };

describe('the look of an event', () => {
  it('offers only colours that are seen on light and on dark', () => {
    for (const { value } of COLOURS) for (const paper of ['#ffffff', '#121212']) expect(getContrastRatio(value, paper)).toBeGreaterThanOrEqual(3);
  });

  it('is chosen from a set', async () => {
    const api = edit();
    await pick('Colour', 'Teal');
    await pick('Background', 'Dark');
    expect(await saved(api)).toMatchObject({ colour: '#0f766e', look: 'dark', imageCredit: '' });
  });

  it('may be a colour of their own', async () => {
    const api = edit({ colour: '#123456', look: 'light' });
    expect(await screen.findByRole('combobox', { name: 'Colour' })).toHaveTextContent('Another colour');
    expect(await saved(api)).toMatchObject({ colour: '#123456', look: 'light' });
  });
});

describe('a free photo', () => {
  it('is found, taken and credited, and the credit goes with it', async () => {
    const api = edit();
    await press('Find a free photo');
    const box = within(await screen.findByRole('dialog'));
    expect(box.getByLabelText('What it shows')).toHaveValue('Yoga');
    fireEvent.click(box.getByRole('button', { name: 'Search' }));
    fireEvent.click(await box.findByRole('button', { name: 'Use Mats' }));
    expect(await screen.findByText('Photo: Ann, Pexels')).toBeInTheDocument();
    expect(box.queryByRole('button', { name: 'Use Photo without a title' })).not.toBeInTheDocument();
    expect(api.to(`POST ${API}/photos/take`)[0]!.body).toEqual({ url: photo.url, title: 'Mats', author: 'Ann', source: 'Pexels' });
    expect(await saved(api)).toMatchObject({ image: 'f9', imageCredit: 'Ann, Pexels' });
  });

  it('keeps the credit of the picture it has, and drops it with the picture', async () => {
    const api = edit({ image: 'f1', imageCredit: 'Bo, Pixabay' }, { image: { id: 'f1', name: 'a.png', mime: 'image/png', size: 5 } });
    expect(await screen.findByText('Photo: Bo, Pixabay')).toBeInTheDocument();
    fireEvent.click(await screen.findByTestId('CancelIcon'));
    expect(await saved(api)).toMatchObject({ image: '', imageCredit: '' });
  });

  it('says when nothing is found or it cannot be taken', async () => {
    const api = edit();
    api.set(`POST ${API}/photos/take`, { status: 409, body: { error: 'This photo is gone.' } });
    await press('Find a free photo');
    click('Search');
    await press('Use Mats');
    expect(await screen.findByText('This photo is gone.')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Use Mats' })).toBeEnabled());
    api.set(`POST ${API}/photos`, { photos: [] });
    type('What it shows', 'zzz');
    click('Search');
    expect(await screen.findByText(/^Nothing was found/)).toBeInTheDocument();
    click('Close');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('the booking page', () => {
  const top = () => getComputedStyle(screen.getByRole('main').parentElement!).borderTopColor;
  const other = { id: 'e2', startsAt: '2099-01-01T10:00:00Z' };

  it('wears the colours of the event that is open', async () => {
    visit('/e/e1', { [GET('/events/e1')]: eventFacts({ colour: '#9333ea', look: 'dark', image: 'f1', imageCredit: 'Ann, Pexels', otherDates: [other] }), [GET('/events/e2')]: eventFacts({ id: 'e2', look: 'light' }) });
    expect(await screen.findByText('Photo: Ann, Pexels')).toBeInTheDocument();
    await waitFor(() => expect(top()).toBe('rgb(147, 51, 234)'));
    expect(screen.queryByRole('button', { name: /theme|mode/i })).not.toBeInTheDocument();
    fireEvent.click((await screen.findAllByRole('link', { name: /2099/ }))[0]!);
    await waitFor(() => expect(top()).toBe('rgb(29, 78, 216)'));
    fireEvent.click(screen.getByRole('link', { name: 'Acme Studio' }));
    await waitFor(() => expect(top()).toBe('rgb(29, 78, 216)'));
  });

  it('has only a colour of its own', async () => {
    visit('/e/e1', { [GET('/events/e1')]: eventFacts({ colour: '#0f766e' }) });
    await waitFor(() => expect(top()).toBe('rgb(15, 118, 110)'));
  });

  it('gives its events to other calendars', async () => {
    visit('/', { [GET('/events')]: events(card()) });
    const feed = 'webcal://localhost:3000/api/public/bookings/acme/events.ics';
    expect(await screen.findByRole('link', { name: 'Apple or Outlook' })).toHaveAttribute('href', feed);
    expect(screen.getByRole('link', { name: 'Google Calendar' })).toHaveAttribute('href', `https://calendar.google.com/calendar/r?cid=${encodeURIComponent(feed)}`);
  });

  it('tells that somebody opened the link to join', async () => {
    const { api } = visit('/my#k1', { [GET('/my')]: mine({ link: 'https://meet.example.com/1' }), [POST('/my/join')]: { status: 500, body: {} } });
    fireEvent.click(await screen.findByRole('link', { name: 'https://meet.example.com/1' }));
    await waitFor(() => expect(api.to(POST('/my/join'))).toHaveLength(1));
  });
});
