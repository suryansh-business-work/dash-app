import { downloadBlob } from '@dashapp/platform-ui';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { textOn } from '../public/BookingApp.tsx';
import { serviceFacts } from '../public/HomePage.tsx';
import { bookingOrgOf, browser, withKey } from '../public/page.ts';
import { PlaceText } from '../public/parts.tsx';
import { Price } from '../quote.tsx';
import { click, dialog, from, pick, press, quote, slots, type } from './fixtures.tsx';
import { card, eventFacts, events, facts, GET, here, mine, POST, prove, service, visit } from './visit.tsx';

/** The private key a call carried. */
const keyOf = (call: number) => (vi.mocked(fetch).mock.calls[call]![1]!.headers as Record<string, string>)['x-booking-key'];
const keys = () => vi.mocked(fetch).mock.calls.map((_, i) => keyOf(i)).filter(Boolean);

describe('the page of a business', () => {
  it('is at /p/<organization>', () => {
    expect(bookingOrgOf('/p/acme')).toBe('acme');
    expect(bookingOrgOf('/p/acme/e/e1')).toBe('acme');
    expect(bookingOrgOf('/o/acme')).toBeNull();
  });

  it('opens another site', () => {
    browser.leave('#there');
    expect(window.location.hash).toBe('#there');
  });

  it('writes on any colour so that it can be read', () => {
    expect(textOn('#1d4ed8')).toBe('#ffffff');
    expect(textOn('#ffd400')).toBe('#000000');
  });

  it('says in plain words when something between us and the server fails', async () => {
    vi.stubGlobal('fetch', vi.fn(() => Promise.resolve(new Response('<h1>Bad gateway</h1>', { status: 502 }))));
    await expect(withKey('/x', 'key')).rejects.toThrow('This did not work. Try again in a moment.');
    vi.unstubAllGlobals();
  });

  it('says when it is closed, and tries again after a failure', async () => {
    const { unmount } = visit('', { [GET('')]: { status: 404, body: { error: 'Closed.' } } });
    expect(await screen.findByText('This booking page is not open.')).toBeInTheDocument();
    unmount();
    const { api } = visit('', { [GET('')]: { status: 500, body: { error: 'Broken.' } } });
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    expect(api.calls).toHaveLength(1);
  });

  it('has its own look', async () => {
    const { container } = visit('', {}, { logo: true, look: 'dark', shape: 'square', email: 'hi@acme.test', phone: '+49 30 1', website: 'https://acme.test', privacyUrl: 'https://acme.test/privacy', headline: 'Book your hour', about: 'Since 1999.' });
    expect(await screen.findByRole('heading', { name: 'Book your hour' }, { timeout: 10_000 })).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe('Book your hour · Acme Studio'));
    expect(container.querySelector('img[src$="/logo"]')).not.toBeNull();
    expect(screen.queryByRole('button', { name: /dark|light|theme|colour/i })).toBeNull();
    for (const name of ['hi@acme.test', '+49 30 1', 'Website', 'Privacy']) expect(screen.getByRole('link', { name })).toBeInTheDocument();
  });

  it('knows no other addresses', async () => {
    visit('/nope');
    expect(await screen.findByText('There is nothing at this address.')).toBeInTheDocument();
  });

  it('shows the services by category', async () => {
    visit('', {}, {
      serviceCategories: [{ value: 'hair', label: 'Hair' }],
      services: [service({ category: 'hair', image: 'f1', description: 'x'.repeat(200) }), service({ id: 's2', name: 'Talk', category: 'gone', duration: 90, price: 10, perPerson: true, online: true }), service({ id: 's3', name: 'Hello', duration: 15, price: 0 })],
    });
    expect(await screen.findByRole('list', { name: 'Hair' })).toBeInTheDocument();
    expect(within(screen.getByRole('list', { name: 'More' })).getAllByRole('listitem')).toHaveLength(2);
    expect(screen.getByText(/^1 h 30 min · .*10.* per person · online$/)).toBeInTheDocument();
    expect(screen.getByText('15 min · Free')).toBeInTheDocument();
    expect(screen.getByText(`${'x'.repeat(140)}…`)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('link', { name: 'Choose a time: Hello' }));
    expect(here()).toBe('/s/s3');
  });

  it('shows no block of services or places without any', async () => {
    visit('', {}, { services: [], places: [] });
    expect(await screen.findByRole('heading', { name: 'Book with Acme Studio' })).toBeInTheDocument();
    expect(screen.queryByText('Book a time')).toBeNull();
    expect(screen.queryByText('Where we are')).toBeNull();
  });

  it('finds events by words, category, place and day, page by page', async () => {
    const all = { ...events(card({ image: 'f2', leader: 'Ben' }), card({ id: 'e2', title: 'Pilates', left: 1, price: 0 }), card({ id: 'e3', title: 'Chess', left: 0 }), card({ id: 'e4', title: 'Run', open: false })), total: 30 };
    const place = { id: 'p2', name: 'Harbour', address: '', city: '', phone: '+49 1', map: 'https://maps.example.com', directions: '', facilities: [] };
    const { api } = visit('', { [GET('/events')]: all }, { eventCategories: [{ value: 'sport', label: 'Sport' }], places: [{ id: 'p1', name: 'Main Street', address: '', city: '', phone: '', map: '', directions: '', facilities: [] }, place] });
    const asked = () => Object.fromEntries(api.to(GET('/events')).at(-1)!.query);
    expect(await screen.findByText(/with Ben · .* · 5 places left$/)).toBeInTheDocument();
    for (const text of [/Free · 1 place left$/, /full, with a waiting list$/, /booking is closed$/]) expect(screen.getByText(text)).toBeInTheDocument();
    click('Later');
    await waitFor(() => expect(asked()).toEqual({ page: '2' }));
    expect(await screen.findByText('2 of 2')).toBeInTheDocument();
    click('Earlier');
    await waitFor(() => expect(asked()).toEqual({}));
    type('Search', 'yo');
    await pick('Category', 'Sport');
    await pick('Place', 'Harbour');
    type('From', '2027-03-01');
    type('Until', '2027-03-31');
    await waitFor(() => expect(asked()).toEqual({ q: 'yo', category: 'sport', place: 'p2', from: '2027-03-01', until: '2027-03-31' }));
    api.set(GET('/events'), events());
    type('Search', 'nothing');
    expect(await screen.findByText(/^No event fits/)).toBeInTheDocument();
    api.set(GET('/events'), { status: 500, body: { error: 'Broken.' } });
    type('Search', 'more');
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
  });

  it('sends news of events of a kind', async () => {
    const { api } = visit('', { [POST('/follow')]: {} }, { eventCategories: [{ value: 'sport', label: 'Sport' }] });
    await press('Tell me about new events');
    await prove();
    expect(await screen.findByText(/^News goes to/)).toBeInTheDocument();
    click('Keep me posted');
    expect(await screen.findByText('Enter your name.')).toBeInTheDocument();
    type(/^Your name/, 'Ida Moe');
    await pick('About', 'Sport');
    click('Keep me posted');
    expect(await screen.findByText('We write to you when there is a new event.')).toBeInTheDocument();
    expect(api.to(POST('/follow'))[0]!.body).toEqual({ name: 'Ida Moe', category: 'sport', event: '', proof: 'proof1' });
  });

  it('stops the news only after a click', async () => {
    const { api } = visit('/stop#secret1', { [POST('/unfollow')]: { status: 404, body: null } });
    expect(await screen.findByRole('heading', { name: 'No more news' })).toBeInTheDocument();
    expect(api.to(POST('/unfollow'))).toHaveLength(0);
    click('Stop these messages');
    expect(await screen.findByText('This did not work. Try again in a moment.')).toBeInTheDocument();
    api.set(POST('/unfollow'), { ok: true });
    click('Stop these messages');
    expect(await screen.findByText('You get no more of these messages.')).toBeInTheDocument();
    expect(keys()).toEqual(['secret1', 'secret1']);
  });
});

describe('an email address', () => {
  const start = async (routes: Record<string, unknown> = {}) => { const v = visit('/e/e1', { [GET('/events/e1')]: eventFacts(), ...routes }); await screen.findByLabelText(/^Email/); return v; };

  it('is shown to be theirs with a code', async () => {
    const { api } = await start({ [POST('/verify')]: { status: 400, body: { error: 'Wrong.', fields: { code: 'This is not the code we sent.' } } } });
    click('Send me a code');
    expect(await screen.findByText('Enter your email address.')).toBeInTheDocument();
    type(/^Email/, 'ida@example.com');
    click('Send me a code');
    await screen.findByText('ida@example.com');
    type(/^Code/, '12');
    click('Confirm');
    expect(await screen.findByText('The code has 6 digits.')).toBeInTheDocument();
    type(/^Code/, '123456');
    click('Confirm');
    expect(await screen.findByText('This is not the code we sent.')).toBeInTheDocument();
    api.set(POST('/code'), { status: 429, body: { error: 'Wait a minute.' } });
    click('Send a new code');
    expect(await screen.findByText('Wait a minute.')).toBeInTheDocument();
    api.set(POST('/code'), { ticket: 't1' });
    click('Send a new code');
    expect(await screen.findByText('A new code is on its way.')).toBeInTheDocument();
    api.set(POST('/verify'), { proof: 'proof1' });
    type(/^Code/, '123456');
    click('Confirm');
    expect(await screen.findByLabelText(/^Your name/)).toBeInTheDocument();
    expect(api.to(POST('/verify')).at(-1)!.body).toEqual({ ticket: 't1', code: '123456' });
  });

  it('can be changed', async () => {
    await start();
    type(/^Email/, 'ida@example.com');
    click('Send me a code');
    await press('Use another address');
    expect(screen.getByLabelText(/^Email/)).toBeInTheDocument();
  });
});

describe('booking a service', () => {
  const BEN = { id: 'r1', name: 'Ben', title: 'Barber', bio: 'Ten years of cuts.', photo: 'f3' };
  const full = service({ maxGuests: 3, image: 'f1', approval: true, people: [BEN, { ...BEN, id: 'r2', name: 'Ada', title: '', photo: null }], questions: [{ question: 'Allergies?', needed: true, kind: 'text', options: [] }, { question: 'Music?', needed: false, kind: 'text', options: [] }] });
  const book = { [POST('/book')]: { ...mine(), key: 'key1' }, [GET('/my')]: mine() };

  it('goes from the time to the booking', async () => {
    const { api } = visit('/s/s1', book, { services: [full], terms: 'Be on time.', privacyUrl: 'https://acme.test/privacy' });
    await pick('How many people?', '2 people');
    click(/^Ben/);
    expect(await screen.findByText('Ten years of cuts.')).toBeInTheDocument();
    await press(/^10:00/);
    expect(Object.fromEntries(api.to(GET('/slots')).at(-1)!.query)).toMatchObject({ service: 's1', guests: '2', with: 'r1', days: '7' });
    expect(screen.getByText(/^You chose/)).toBeInTheDocument();
    await prove();
    type(await screen.findByLabelText(/^Your name/).then(() => /^Your name/), 'Ida Moe');
    type('Name of person 2', 'Olaf');
    click('Send the request');
    expect(await screen.findByText('Please answer this.')).toBeInTheDocument();
    expect(screen.getByText('Please accept the rules to book.')).toBeInTheDocument();
    type(/^Allergies\?/, 'None');
    expect(await screen.findByText('You pay at your visit.')).toBeInTheDocument();
    click('I accept these rules and terms', 'checkbox');
    click('Send the request');
    await waitFor(() => expect(here()).toBe('/my#key1'));
    expect(api.to(POST('/book'))[0]!.body).toMatchObject({
      service: 's1', start: '2027-03-01T10:00:00Z', with: 'r1', guests: 2, names: ['Ida Moe', 'Olaf'], answers: ['None', ''], proof: 'proof1', accepted: true, overlapOk: false, offer: '',
    });
    expect(await screen.findByText(/^Your booking is confirmed/)).toBeInTheDocument();
  });

  it('asks before two bookings at one time, and sends one attempt twice', async () => {
    const clash = { status: 409, body: { error: 'You are busy.', overlap: { what: 'Yoga' } } };
    const { api } = visit('/s/s1', { ...book, [POST('/book')]: ({ body }: { body: { overlapOk: boolean } }) => (body.overlapOk ? { ...mine(), key: 'key1' } : clash), [POST('/quote')]: quote({ total: 0 }) });
    await press(/^10:00/);
    await prove();
    await screen.findByLabelText(/^Your name/);
    type(/^Your name/, 'Ida Moe');
    click('I accept these rules', 'checkbox');
    click('Book');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByText('You are busy.')).toBeInTheDocument();
    await press('Book');
    const ask = await dialog();
    expect(ask.getByText('You already have Yoga at that time.')).toBeInTheDocument();
    fireEvent.click(ask.getByRole('button', { name: 'Book' }));
    await waitFor(() => expect(here()).toBe('/my#key1'));
    const tries = api.to(POST('/book')).map((c) => (c.body as { attempt: string }).attempt);
    expect(new Set(tries).size).toBe(1);
  });

  it('says why it did not work, and stops robots', async () => {
    const { api } = visit('/s/s1', { [POST('/book')]: { status: 409, body: { error: 'This time was just taken.' } }, [POST('/quote')]: quote({ now: 40 }) }, { services: [service({ payment: 'before', place: '' })] });
    await press(/^10:00/);
    await prove();
    await screen.findByLabelText(/^Your name/);
    expect(await screen.findByText(/^It is yours once you have paid/)).toBeInTheDocument();
    type(/^Your name/, 'Ida Moe');
    click('I accept these rules', 'checkbox');
    click('Book');
    expect(await screen.findByText('This time was just taken.')).toBeInTheDocument();
    type('Leave this empty', 'https://spam.test');
    click('Book');
    expect(await screen.findByText(/^This could not be sent/)).toBeInTheDocument();
    expect(api.to(POST('/book'))).toHaveLength(1);
  });

  it('long rules are read to the end before they can be accepted', async () => {
    const tall = vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(900);
    const seen = vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(280);
    const start = async () => {
      const view = visit('/s/s1', book, { terms: 'Be on time.' });
      await press(/^10:00/);
      await prove();
      await screen.findByLabelText(/^Your name/);
      return { ...view, box: screen.getByRole('region', { name: 'Rules and terms' }), accept: screen.getByRole('checkbox', { name: 'I accept these rules and terms' }) };
    };
    const { box, accept, unmount } = await start();
    expect(accept).toBeDisabled();
    expect(accept).toHaveAccessibleDescription('Read them to the end first.');
    expect(box).toHaveAttribute('tabindex', '0');
    fireEvent.scroll(box, { target: { scrollTop: 200 } });
    expect(accept).toBeDisabled();
    fireEvent.scroll(box, { target: { scrollTop: 620 } });
    expect(accept).toBeEnabled();
    expect(screen.queryByRole('button', { name: 'I have read it to the end' })).toBeNull();
    fireEvent.scroll(box, { target: { scrollTop: 0 } });
    expect(accept).toBeEnabled();
    unmount();

    // With a screen reader or the keyboard: the button after the last line.
    const again = await start();
    click('I have read it to the end');
    expect(again.accept).toBeEnabled();
    expect(again.box).toHaveFocus();
    tall.mockRestore();
    seen.mockRestore();
  });

  it('that is gone cannot be booked', async () => {
    visit('/s/old');
    expect(await screen.findByText('This cannot be booked any more.')).toBeInTheDocument();
  });

  it('has no free time before today', async () => {
    visit('/s/s1', { [GET('/slots')]: slots({ slots: [] }) }, { services: [service({ until: '2001-01-01' })] });
    expect(await screen.findByText(/^No free time/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Later' })).toBeDisabled();
  });
});

describe('an event', () => {
  const open = (e = eventFacts(), path = '/e/e1', routes: Record<string, unknown> = {}) => visit(path, { [GET('/events/e1')]: e, ...routes }, { eventCategories: [{ value: 'sport', label: 'Sport' }] });

  it('tells all about itself and has other dates', async () => {
    open(eventFacts({ category: 'sport', room: 'Studio', interested: 4, image: 'f1', prepare: 'Bring water.', otherDates: [{ id: 'e2', startsAt: from(96) }], place: '' }), '/e/e1', { [GET('/events/e2')]: eventFacts({ id: 'e2', title: 'Pilates' }) });
    expect(await screen.findByText(/^Sport · .* · Studio · 4 people interested$/)).toBeInTheDocument();
    expect(screen.getByText('Bring water.')).toBeInTheDocument();
    fireEvent.click(within(screen.getByRole('region', { name: 'Other dates' })).getByRole('link'));
    expect(await screen.findByRole('heading', { name: 'Pilates' })).toBeInTheDocument();
  });

  it('puts people on the waiting list when it is too full for them', async () => {
    const { api } = open(eventFacts({ left: 1, questions: [{ question: 'Level?', needed: true, kind: 'text', options: [] }] }), '/e/e1', { [POST('/wait')]: { place: 3 } });
    await pick('How many people?', '2 people');
    expect(await screen.findByText(/^There is only room for 1 person\./)).toBeInTheDocument();
    await prove();
    await screen.findByLabelText(/^Your name/);
    type(/^Your name/, 'Ida Moe');
    click('Put me on the list');
    expect(await screen.findByText(/^You are number 3 on the waiting list/)).toBeInTheDocument();
    expect(api.to(POST('/wait'))[0]!.body).toMatchObject({ event: 'e1', guests: 2, name: 'Ida Moe', proof: 'proof1' });
    expect(api.to(POST('/quote'))).toHaveLength(0);
  });

  it('keeps an offered place for who holds its key', async () => {
    const { api } = open(eventFacts({ left: 0 }), '/e/e1#offer1', { [GET('/offer')]: { event: 'e1', name: 'Zoe', phone: '', guests: 2, until: from(5) }, [POST('/book')]: { ...mine(), key: 'key1' }, [GET('/my')]: mine() });
    expect(await screen.findByText(/^We keep 2 people for you until/)).toBeInTheDocument();
    expect(screen.getByLabelText(/^Your name/)).toHaveValue('Zoe');
    expect(keys()).toContain('offer1');
    click('I accept these rules', 'checkbox');
    click('Tell me by email about new events', 'checkbox');
    click('Book');
    await waitFor(() => expect(here()).toBe('/my#key1'));
    expect(api.to(POST('/book'))[0]!.body).toMatchObject({ offer: 'offer1', guests: 2, proof: '', news: true });
  });

  it('says when an offer ran out, and everybody can wait again', async () => {
    open(eventFacts({ left: 0, maxGuests: 1 }), '/e/e1#old', { [GET('/offer')]: { status: 404, body: { error: 'Gone.' } } });
    expect(await screen.findByText(/^This place was not taken in time/)).toBeInTheDocument();
    expect(screen.getByText(/^Every place is taken\./)).toBeInTheDocument();
  });

  it.each([['cancelled', 'This event was cancelled.'], ['completed', 'This event is over.'], ['published', 'Booking for this event is closed.']])('that is %s cannot be booked', async (status, text) => {
    open(eventFacts({ status, open: false }));
    expect(await screen.findByText(text)).toBeInTheDocument();
  });

  it('sends news about itself', async () => {
    const { api } = open(eventFacts({ open: false }), '/e/e1', { [POST('/follow')]: {} });
    await press('Keep me posted about this event');
    await prove();
    await screen.findByLabelText(/^Your name/);
    type(/^Your name/, 'Ida Moe');
    click('Keep me posted');
    expect(await screen.findByText('We write to you when there is news about this event.')).toBeInTheDocument();
    expect(api.to(POST('/follow'))[0]!.body).toMatchObject({ event: 'e1' });
  });

  it('that is gone says so', async () => {
    visit('/e/e9');
    expect(await screen.findByText('This event is not on the page any more.')).toBeInTheDocument();
  });
});

vi.mock('@dashapp/platform-ui', async (original) => ({ ...await original<object>(), downloadBlob: vi.fn() }));

describe('my booking', () => {
  const open = (b = mine(), routes: Record<string, unknown> = {}, page = {}) => visit('/my#key1', { [GET('/my')]: b, ...routes }, page);
  const status = () => screen.findByRole('alert');

  it('needs the link from the message', async () => {
    visit('/my');
    expect(await screen.findByText(/^Open your booking with the link/)).toBeInTheDocument();
  });

  it('is read with the private key in a header, again after a failure', async () => {
    const { api } = open({ status: 404, body: { error: 'This link does not work any more.' } } as never);
    expect(await screen.findByText('This link does not work any more.')).toBeInTheDocument();
    api.set(GET('/my'), mine());
    click('Try again');
    expect(await screen.findByRole('heading', { name: 'Haircut' })).toBeInTheDocument();
    expect(new Set(keys())).toEqual(new Set(['key1']));
    expect(api.calls.every((c) => !c.query.toString().includes('key1'))).toBe(true);
  });

  it('shows the tickets and what to know', async () => {
    const { api } = open(mine({ guests: [{ name: 'Ida Moe', code: 'AAAA2222BBBB3333', qr: ['10', '01'], came: true }, { name: '', code: 'CCCC2222DDDD3333', qr: null, came: false }], link: 'https://meet.example.com/1', prepare: 'Come early.' }), { [GET('/my/tickets')]: new Response('pdf'), [GET('/my/calendar')]: { status: 500, body: { error: 'Broken.' } } });
    expect(await screen.findByRole('img', { name: 'Ticket of Ida Moe' })).toBeInTheDocument();
    for (const text of ['AAAA 2222 BBBB 3333', 'Used', 'Person 2', 'Come early.']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'https://meet.example.com/1' })).toBeInTheDocument();
    click('Tickets as PDF');
    await waitFor(() => expect(downloadBlob).toHaveBeenCalledWith(expect.anything(), 'BK-1.pdf'));
    click('Add to my calendar');
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    expect(api.to(GET('/my/calendar'))).toHaveLength(1);
  });

  it('gets the names of who comes', async () => {
    const two = [{ name: 'Ida Moe', code: 'A', qr: null, came: false }, { name: '', code: 'B', qr: null, came: false }];
    const { api } = open(mine({ guests: two }), { [POST('/my/names')]: mine({ guests: [two[0]!, { ...two[1]!, name: 'Olaf' }] }) });
    expect(await screen.findByLabelText('Name of person 2')).toBeInTheDocument();
    type('Name of person 2', 'Olaf');
    click('Save the names');
    expect(await screen.findByText('The names are saved.')).toBeInTheDocument();
    expect(api.to(POST('/my/names'))[0]!.body).toEqual({ names: ['Ida Moe', 'Olaf'] });
  });

  it('is talked about', async () => {
    const talk = [{ at: from(-1), from: 'visitor' as const, name: 'Ida Moe', text: 'Parking?' }, { at: from(0), from: 'team' as const, name: 'Asha Rao', text: 'Behind the house.' }];
    const { api } = open(mine(), { [POST('/my/say')]: mine({ talk }) });
    await press('Send');
    expect(await screen.findByText('Write something first.')).toBeInTheDocument();
    type(/^Your message/, 'Parking?');
    click('Send');
    expect(within(await screen.findByRole('list', { name: 'Messages so far' })).getByText(/^You, /)).toBeInTheDocument();
    expect(screen.getByText(/^Asha Rao, /)).toBeInTheDocument();
    expect(api.to(POST('/my/say'))[0]!.body).toEqual({ text: 'Parking?' });
  });

  it('is cancelled with a reason, and says what comes back', async () => {
    const { api } = open(mine({ paid: 40, back: 20 }), { [POST('/my/cancel')]: mine({ status: 'cancelled', refundDue: 20, canCancel: false, canMove: false }) }, { cancelReasons: [{ value: 'ill', label: 'I am ill' }] });
    await press('Cancel');
    expect((await dialog()).getByText(/^You get .*20.* of .*40.* back\.$/)).toBeInTheDocument();
    await pick('Why?', 'I am ill');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel the booking' }));
    expect(await screen.findByText(/^This booking is cancelled\./)).toHaveTextContent(/You get .*20.* back/);
    expect(api.to(POST('/my/cancel'))[0]!.body).toEqual({ reason: 'ill', note: '' });
    expect(screen.queryByRole('button', { name: 'Add to my calendar' })).toBeNull();
  });

  it('costs nothing to cancel when nothing was paid', async () => {
    open();
    await press('Cancel');
    expect((await dialog()).getByText(/^You have paid nothing/)).toBeInTheDocument();
    expect((await dialog()).queryByRole('combobox')).toBeNull();
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('moves to another time with somebody else', async () => {
    const person = (id: string, name: string) => ({ id, name, title: '', bio: '', photo: null });
    const { api } = open(mine(), { [POST('/my/move')]: mine({ canMove: false }) }, { services: [service({ people: [person('r1', 'Ben'), person('r2', 'Ada')] })] });
    await press('Move');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Move' }));
    expect(await screen.findByText('Choose a time.')).toBeInTheDocument();
    await pick('With', 'Ada');
    await press(/^10:00/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Move' }));
    expect(await screen.findByText('Your booking is moved.')).toBeInTheDocument();
    expect(api.to(POST('/my/move'))[0]!.body).toMatchObject({ start: '2027-03-01T10:00:00Z', with: 'r2' });
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Move' })).toBeNull());
  });

  it('moves to another event with room', async () => {
    const all = events(card(), card({ id: 'e2', title: 'Pilates' }), card({ id: 'e3', title: 'Chess', left: 0 }));
    const { api, unmount } = open(mine({ event: 'e1', service: '' }), { [GET('/events')]: all, [POST('/my/move')]: mine({ event: 'e2' }) });
    await press('Move');
    await pick(/^To this event/, /^Pilates/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Move' }));
    await waitFor(() => expect(api.to(POST('/my/move'))[0]?.body).toMatchObject({ event: 'e2' }));
    unmount();
    open(mine({ event: 'e1', service: '' }), { [GET('/events')]: events(card()) });
    await press('Move');
    expect(await screen.findByText('There is no other event with room for you.')).toBeInTheDocument();
  });

  it('of a service that is gone can still move', async () => {
    open(mine({ service: 'old', place: '' }));
    await press('Move');
    expect(await screen.findByRole('button', { name: /^10:00/ })).toBeInTheDocument();
  });

  it('that waits for the money says how to pay', async () => {
    const { unmount } = open(mine({ status: 'pending', owed: 20, holdUntil: from(1), payNote: 'Pay with your card.', payLink: 'https://pay.example.com/BK-1', discount: 5, refunded: 1, paid: 1 }));
    expect(await status()).toHaveTextContent(/^Pay .*20.* by .* to keep your place\.$/);
    expect(screen.getByRole('link', { name: /^Pay .*20/ })).toHaveAttribute('href', 'https://pay.example.com/BK-1');
    expect(screen.queryByRole('list', { name: 'Tickets' })).toBeNull();
    unmount();
    open(mine({ status: 'pending', owed: 20 }));
    expect(await status()).toHaveTextContent(/^Pay [^b]*to keep your place\.$/);
  });

  describe('paid online', () => {
    const page = (status = 'none', url = '', on = true) => ({ payPage: { on, status, url } });
    const owing = (change: Partial<ReturnType<typeof mine>> = {}) => mine({ status: 'pending', owed: 20, payLink: 'https://pay.example.com/BK-1', ...page(), ...change });
    const button = /^Pay .*20.* online$/;
    beforeEach(() => sessionStorage.clear());

    it('leads to the page of the gateway, which never sees the private key', async () => {
      const leave = vi.spyOn(browser, 'leave').mockReturnValue();
      const { api } = open(owing(), { [POST('/my/pay')]: owing(page('open', 'https://gateway.example.com/1')) });
      expect(await screen.findByRole('button', { name: button })).toBeInTheDocument();
      expect(screen.queryByRole('link', { name: /^Pay / })).toBeNull();
      expect(screen.queryByText('Pay at your visit.')).toBeNull();
      click(button);
      expect(screen.getByRole('button', { name: 'Opening the payment page…' })).toBeDisabled();
      await waitFor(() => expect(leave).toHaveBeenCalledWith('https://gateway.example.com/1'));
      expect(await screen.findByRole('button', { name: button })).toBeEnabled();
      expect(api.to(POST('/my/pay'))).toHaveLength(1);
      expect(sessionStorage.getItem('booking-to-pay')).toBe('key1');
      leave.mockRestore();
    });

    it('falls back to the own link when no gateway answers', async () => {
      const { api } = open(owing({ payNote: 'Or by bank.' }), { [POST('/my/pay')]: owing(page('waiting')) });
      await press(button);
      expect(await screen.findByText(/^The payment page is being made\./)).toBeInTheDocument();
      api.set(POST('/my/pay'), owing(page('failed')));
      click(button);
      expect(await screen.findByText(/^Online payment did not open\. Use the link below\./)).toBeInTheDocument();
      expect(screen.getByRole('link', { name: /^Pay .*20/ })).toHaveAttribute('href', 'https://pay.example.com/BK-1');
      api.set(POST('/my/pay'), owing({ ...page('failed'), payLink: null }));
      click(button);
      expect(await screen.findByText(/Try again, or contact us\.$/)).toBeInTheDocument();
      api.set(POST('/my/pay'), { status: 409, body: { error: 'This booking cannot be paid online now.' } });
      click(button);
      expect(await screen.findByText('This booking cannot be paid online now.')).toBeInTheDocument();
      expect(sessionStorage).toHaveLength(0);
    });

    it('opens the booking again after the way back', async () => {
      sessionStorage.setItem('booking-to-pay', 'key1');
      const { api, unmount } = visit('/my?paid=1', { [GET('/my')]: owing() });
      expect(await screen.findByText(/^If you have paid, it takes a moment/)).toBeInTheDocument();
      expect(new Set(keys())).toEqual(new Set(['key1']));
      api.set(GET('/my'), mine({ paid: 40 }));
      click('Check again');
      expect(await screen.findByText(/^Your booking is confirmed\./)).toBeInTheDocument();
      expect(screen.queryByText(/^If you have paid/)).toBeNull();
      unmount();
      // Paid from the app, or in another window: this one knows no booking.
      sessionStorage.clear();
      visit('/my?paid=1');
      expect(await screen.findByText(/^Thank you\. We write to you/)).toBeInTheDocument();
    });
  });

  it('can be paid for at the visit', async () => {
    open(mine({ payLink: 'https://pay.example.com/BK-1' }));
    expect(await screen.findByText('Pay at your visit.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /^Pay .*40/ })).toBeInTheDocument();
  });

  it.each([
    [{ status: 'pending', waitTeam: true }, /^We have your request/], [{ status: 'completed', price: 0 }, /Thank you for coming\.$/], [{ status: 'no-show' }, /^We did not see you/], [{ status: 'cancelled', cancelNote: 'We are closed.' }, /We are closed\./],
  ])('says how it stands: %j', async (change, text) => {
    open(mine(change));
    expect(await status()).toHaveTextContent(text);
  });
});

describe('the cleaning fee and what a place has', () => {
  it('are told before anybody books', async () => {
    const tell = (n: number) => `€${n}`;
    expect(serviceFacts(service({ price: 0, fee: 5 }), tell).filter(Boolean)).toEqual(['1 h', '€5 cleaning fee']);
    expect(serviceFacts(service({ price: 0 }), tell).filter(Boolean)).toEqual(['1 h', 'Free']);
    expect(serviceFacts(service({ price: 9, fee: 5, perPerson: true }), tell).filter(Boolean)).toEqual(['1 h', '€9 per person', '€5 cleaning fee']);
    render(<PlaceText place={{ ...facts().places[0]!, facilities: ['Parking', 'Wi-Fi'] }} />);
    expect(screen.getByText('There is: Parking, Wi-Fi')).toBeInTheDocument();
    render(<Price answer={{ wish: '', problem: '', coupon: '', quote: quote({ total: 45, fee: 5 }) }} money={tell} />);
    expect(screen.getByRole('status')).toHaveTextContent('Price: €45With the cleaning fee: €5');
  });

  it('is a line of its own in the payment of a booking', async () => {
    visit('/my#key1', { [GET('/my')]: mine({ price: 45, fee: 5 }) });
    expect(await screen.findByText('Cleaning fee in it')).toBeInTheDocument();
  });
});
