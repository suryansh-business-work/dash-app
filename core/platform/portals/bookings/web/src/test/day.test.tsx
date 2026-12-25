import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import encodeQR from 'qr';
import type { Calendar } from '../api.ts';
import { CalendarPage, drawn } from '../CalendarPage.tsx';
import { CheckIn } from '../CheckIn.tsx';
import { custom } from '../custom.tsx';
import { QrReader } from '../qrReader.ts';
import { Today } from '../Today.tsx';
import portal from '../../../portal.json';
import { API, click, eventRow, from, here, open, pick, press, row, today, type } from './fixtures.tsx';

it('every section with a page of its own has one', () => {
  expect(portal.sections.filter((s) => s.kind === 'custom').map((s) => s.id).sort()).toEqual(Object.keys(custom).sort());
});

describe('today', () => {
  const show = (facts: ReturnType<typeof today>) => open(Today, 'today', { [`GET ${API}/today`]: facts });

  it('shows a quiet day, and says when the booking page is closed', async () => {
    show(today({ page: false }));
    expect(await screen.findByText('Nobody is booked today.')).toBeInTheDocument();
    for (const text of ['No event today.', 'Nothing waits.', 'Nothing to give back.', 'Every event has the people it needs.', 'Add people and rooms to see it.']) expect(screen.getByText(text)).toBeInTheDocument();
    click('Open the settings');
    expect(here()).toBe('/settings');
  });

  it('shows who comes and what needs somebody', async () => {
    show(today({
      visits: [row({ guests: 2 }), row({ id: 'b2', name: 'Olaf', with: null })], events: [eventRow()], pending: [row({ id: 'b3', name: 'Zoe', status: 'pending' })], refunds: [row({ id: 'b4', name: 'Max', refundDue: 15, status: 'cancelled' })],
      atRisk: [eventRow({ id: 'e2', title: 'Pilates', held: 45, shortfall: 70 }), eventRow({ id: 'e3', title: 'Spin' })], heldAtRisk: 45, load: [{ id: 'r1', name: 'Ben', used: 10, open: 40 }, { id: 'r2', name: 'Studio', used: 0, open: 0 }],
    }));
    expect(await screen.findByText(/^10:00.am · Haircut · 2 people · with Ben$/i)).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Ben: 25% booked' })).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Studio: 0% booked' })).toBeInTheDocument();
    expect(screen.getByText(/15.* to give back$/)).toBeInTheDocument();
    expect(screen.getByText(/^3 of 5 needed \(2 more\), decided.* · .*45.* would go back · .*70.* short of its costs$/)).toBeInTheDocument();
    expect(screen.getByText('Paid for events with too few people')).toBeInTheDocument();
    click('Pilates');
    expect(here()).toBe('/events/e2');
    click('Ida Moe');
    expect(here()).toBe('/bookings/b1');
  });

  it('starts a new booking', async () => {
    show(today());
    await press('New booking');
    expect(here()).toBe('/bookings/new');
  });
});

describe('the calendar', () => {
  const now = new Date();
  const day = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
  const facts: Calendar = {
    timeZone: 'UTC', closed: [day], visits: [row({ startsAt: `${day}T09:00:00Z`, endsAt: `${day}T10:00:00Z`, timeZone: 'UTC', status: 'pending' })],
    events: [{ ...eventRow({ startsAt: `${day}T17:00:00Z`, endsAt: `${day}T18:00:00Z`, timeZone: 'UTC' }), status: 'draft' }], blocks: [], free: [],
  };

  it('draws each at the hours of its place', () => {
    const [closed, visit, event] = drawn({ ...facts, visits: [row({ status: 'completed', with: null })], events: [{ ...eventRow(), status: 'published' }] });
    expect(closed).toMatchObject({ title: 'Closed', start: day, done: true });
    expect(visit).toEqual({ id: 'bookings/b1', title: 'Haircut: Ida Moe', start: '2027-03-01T10:00', end: '2027-03-01T11:00', done: true, subtitle: '1 person' });
    expect(event).toMatchObject({ start: '2027-03-01T18:00', done: false, subtitle: '3 of 10 booked' });
    expect(drawn(facts)[1]!.subtitle).toBe('Ben · 1 person · waiting');
    expect(drawn(facts)[2]!.subtitle).toBe('3 of 10 booked · draft');
  });

  it('opens what is clicked, and days off are not clicked', async () => {
    open(CalendarPage, 'calendar', { [`GET ${API}/calendar`]: facts });
    fireEvent.click((await screen.findAllByRole('button', { name: /Closed/ }))[0]!);
    expect(here()).toBe('/calendar');
    fireEvent.click(screen.getAllByRole('button', { name: /Haircut: Ida Moe/ })[0]!);
    expect(here()).toBe('/bookings/b1');
  });

  it('is narrowed to a person and a place, and reads again after a failure', async () => {
    const { api } = open(CalendarPage, 'calendar', { [`GET ${API}/calendar`]: { status: 500, body: { error: 'Broken.' } } });
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    api.set(`GET ${API}/calendar`, facts);
    await pick('Person or room', 'Ben');
    await pick('Place', 'Main Street');
    await waitFor(() => expect(Object.fromEntries(api.to(`GET ${API}/calendar`).at(-1)!.query)).toMatchObject({ resource: 'r1', place: 'p1' }));
    expect(await screen.findByText(/^Each time is the one on the clock/)).toBeInTheDocument();
  });
});

describe('the reader for browsers without one', () => {
  const CODE = 'AAAA2222BBBB3333';
  /** A picture with a ticket's code in it, or a white one. */
  const drawnAt = (code: string) => (_x: number, _y: number, width: number, height: number) => {
    const rows = code ? encodeQR(code, 'raw', { border: 4 }) : [[false]];
    const data = new Uint8ClampedArray(width * height * 4).fill(255);
    for (let y = 0; y < height; y++) {
      for (let x = 0; x < width; x++) {
        if (rows[Math.floor((y * rows.length) / height)]![Math.floor((x * rows.length) / width)]) data.set([0, 0, 0], (y * width + x) * 4);
      }
    }
    return { data };
  };
  const film = (videoWidth: number, videoHeight: number) => ({ videoWidth, videoHeight }) as HTMLVideoElement;
  const paper = (code: string) => vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ drawImage: vi.fn(), getImageData: drawnAt(code) } as never);

  afterEach(() => { vi.restoreAllMocks(); vi.unstubAllGlobals(); });

  it('finds a code in the picture of the camera', async () => {
    paper(CODE);
    expect(await new QrReader().detect(film(1200, 1200))).toEqual([{ rawValue: CODE }]);
  });

  it('finds nothing where there is nothing', async () => {
    paper('');
    expect(await new QrReader().detect(film(320, 240))).toEqual([]);
    expect(await new QrReader().detect(film(0, 0))).toEqual([]);
    expect(await new QrReader().detect(film(320, 0))).toEqual([]);
  });

  it('is used at the door', async () => {
    paper(CODE);
    vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { mediaDevices: { getUserMedia: () => Promise.resolve({ getTracks: () => [] }) } }));
    vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
    for (const side of ['videoWidth', 'videoHeight'] as const) vi.spyOn(HTMLVideoElement.prototype, side, 'get').mockReturnValue(400);
    const { api } = open(CheckIn, 'check-in', { [`GET ${API}/today`]: today(), [`POST ${API}/check-in`]: { status: 409, body: { error: 'This ticket was used already.' } } });
    click('Use the camera');
    expect(await screen.findByText(/used already/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/check-in`)[0]!.body).toEqual({ code: CODE, event: '' });
  });
});

describe('at the door', () => {
  const IN = `POST ${API}/check-in`;
  const ida = { booking: 'b1', number: 'BK-1', what: 'Yoga', name: 'Ida Moe', came: 1, of: 2, startsAt: from(1), timeZone: 'UTC', unpaid: 15 };
  const show = (answer: unknown, path = 'check-in') => open(CheckIn, path, { [`GET ${API}/today`]: today({ events: [eventRow()] }), [IN]: answer });
  const check = (code: string) => { type('Code on the ticket', code); click('Check'); };

  afterEach(() => vi.unstubAllGlobals());

  it('lets in who has a good ticket, and not who has none', async () => {
    const { api } = show(ida);
    click('Check');
    expect(await screen.findByText('Enter the code on the ticket.')).toBeInTheDocument();
    check('AAAA 2222 BBBB 3333');
    expect(await screen.findByText('Ida Moe can go in.')).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent(/1 of 2 are here\. Still to pay: .*15/);
    expect(api.to(IN)[0]!.body).toEqual({ code: 'AAAA 2222 BBBB 3333', event: '' });
    await waitFor(() => expect(screen.getByLabelText('Code on the ticket')).toHaveValue(''));
    api.set(IN, { status: 409, body: { error: 'This ticket was used already.', cameAt: '2027-03-01T09:05:00Z' } });
    check('XX');
    expect(await screen.findByText('Do not let in.')).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent(/used already\. It was used at 10:05/);
    expect(within(screen.getByRole('list', { name: 'Before that' })).getByText('Went in, Yoga')).toBeInTheDocument();
    api.set(IN, { ...ida, unpaid: 0 });
    check('YY');
    await waitFor(() => expect(screen.getByRole('status')).not.toHaveTextContent('Still to pay'));
    expect(screen.getByText('XX')).toBeInTheDocument();
  });

  it('says so when there is no connection', async () => {
    show(() => { throw new Error('No connection.'); });
    check('AA');
    expect(await screen.findByText(/No connection\./)).toBeInTheDocument();
  });

  it('tells the time in UTC as long as the day is not known', async () => {
    open(CheckIn, 'check-in', { [`GET ${API}/today`]: { status: 500, body: { error: 'Broken.' } }, [IN]: { status: 409, body: { error: 'This ticket was used already.', cameAt: '2027-03-01T09:05:00Z' } } });
    check('AA');
    expect(await screen.findByText(/It was used at 0?9:05/)).toBeInTheDocument();
  });

  it('is at the door of one event', async () => {
    const { api } = show(ida, 'check-in?event=e7');
    expect(await screen.findByRole('combobox', { name: 'At this door' })).toHaveTextContent('The event you came from');
    await pick('At this door', /Yoga/);
    expect(here()).toBe('/check-in?event=e1');
    check('AA');
    await waitFor(() => expect(api.to(IN)[0]?.body).toEqual({ code: 'AA', event: 'e1' }));
    await pick('At this door', 'Every booking');
    expect(here()).toBe('/check-in');
  });

  describe('with a camera', () => {
    const stop = vi.fn();
    const seen: string[] = [];
    const camera = (opened: () => Promise<unknown>) => {
      vi.stubGlobal('BarcodeDetector', class { detect = () => (seen[0] === 'blur' ? Promise.reject(new Error('blur')) : Promise.resolve(seen[0] ? [{ rawValue: seen[0] }] : [])); });
      vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { mediaDevices: { getUserMedia: opened } }));
      vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
    };
    beforeEach(() => { seen.length = 0; stop.mockClear(); });

    it('reads tickets, each once, and lets go of the camera', async () => {
      camera(() => Promise.resolve({ getTracks: () => [{ stop }] }));
      const { api } = show(ida);
      click('Use the camera');
      expect(await screen.findByLabelText('What the camera sees')).toBeInTheDocument();
      seen[0] = 'blur';
      await act(() => new Promise((done) => { setTimeout(done, 300); }));
      seen[0] = 'AAAA2222BBBB3333';
      expect(await screen.findByText('Ida Moe can go in.')).toBeInTheDocument();
      await act(() => new Promise((done) => { setTimeout(done, 600); }));
      expect(api.to(IN)).toHaveLength(1);
      click('Close the camera');
      expect(stop).toHaveBeenCalled();
    });

    it('looks no further when it is closed during a look', async () => {
      camera(() => Promise.resolve({ getTracks: () => [{ stop }] }));
      const looks: Array<(codes: unknown[]) => void> = [];
      vi.stubGlobal('BarcodeDetector', class { detect = () => new Promise((done) => { looks.push(done); }); });
      show(ida);
      click('Use the camera');
      await waitFor(() => expect(looks).toHaveLength(1));
      click('Close the camera');
      await act(async () => looks[0]!([]));
      await act(() => new Promise((done) => { setTimeout(done, 300); }));
      expect(looks).toHaveLength(1);
    });

    it('lets go of a camera that opens too late', async () => {
      let opened!: (s: unknown) => void;
      camera(() => new Promise((done) => { opened = done; }));
      show(ida);
      click('Use the camera');
      click('Close the camera');
      await act(async () => opened({ getTracks: () => [{ stop }] }));
      expect(stop).toHaveBeenCalledTimes(1);
    });

    it('says when its own reader cannot start', async () => {
      camera(() => Promise.resolve({ getTracks: () => [{ stop }] }));
      vi.stubGlobal('BarcodeDetector', class { constructor() { throw new Error('no'); } });
      show(ida);
      click('Use the camera');
      expect(await screen.findByText(/^The camera could not be opened/)).toBeInTheDocument();
    });

    it('says when it may not be used', async () => {
      camera(() => Promise.reject(new Error('denied')));
      show(ida);
      click('Use the camera');
      expect(await screen.findByText(/^The camera could not be opened/)).toBeInTheDocument();
    });
  });
});
