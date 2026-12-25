/** Ratings after a visit, and how often the pages are opened and booked. */
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Insights } from '../api.ts';
import { BookingsPage } from '../bookings/BookingsPage.tsx';
import { EventsPage } from '../events/EventsPage.tsx';
import { InsightsPage } from '../InsightsPage.tsx';
import { API, booking, click, event, from, open, pick, type } from './fixtures.tsx';
import { eventFacts, GET, mine, POST, visit } from './visit.tsx';

// Charts need a canvas, which the test browser has not.
vi.mock('@dashapp/platform-ui', async (original) => ({ ...await original<object>(), TrendChart: ({ title }: { title: string }) => <h3>{title}</h3> }));

describe('a rating', () => {
  it('is given after the visit and can be changed', async () => {
    const over = { status: 'completed', canRate: true };
    const { api } = visit('/my#key1', { [GET('/my')]: mine(over), [POST('/my/rate')]: mine({ ...over, rating: { stars: 4, comment: 'Nice', at: from(0) } }) });
    expect(await screen.findByRole('heading', { name: 'How was it?' })).toBeInTheDocument();
    click('Send my rating');
    expect(await screen.findByText('Choose 1 to 5 stars.')).toBeInTheDocument();
    click('4 stars', 'radio');
    type('Anything to add?', 'Nice');
    click('Send my rating');
    expect(await screen.findByText('Thank you for your rating.')).toBeInTheDocument();
    expect(api.to(POST('/my/rate'))[0]!.body).toEqual({ stars: 4, comment: 'Nice' });
    expect(await screen.findByRole('button', { name: 'Change my rating' })).toBeInTheDocument();
    // The same star again takes it away.
    fireEvent.click(screen.getByRole('radio', { name: '4 stars' }), { clientX: 1 });
    click('Change my rating');
    expect(await screen.findByText('Choose 1 to 5 stars.')).toBeInTheDocument();
  });

  it('is read by the team', async () => {
    const B = `${API}/bookings/b1`;
    const show = (comment: string) => open(BookingsPage, 'bookings/b1', { [`GET ${B}`]: booking({ status: 'completed' }, { rating: { stars: 4, comment, at: from(0) } }) });
    const { unmount } = show('Nice');
    expect(await screen.findByText('4 of 5 stars')).toBeInTheDocument();
    expect(screen.getByText('Nice')).toBeInTheDocument();
    unmount();
    show('');
    expect(await screen.findByText('4 of 5 stars')).toBeInTheDocument();
  });

  it('has an average at its event', async () => {
    open(EventsPage, 'events/e1', { [`GET ${API}/events/e1`]: event({}, { rating: { average: 4.5, count: 1 } }) });
    expect(await screen.findByText('4.5 of 5')).toBeInTheDocument();
    expect(screen.getByText('1 rating')).toBeInTheDocument();
  });
});

describe('views of a page', () => {
  beforeEach(() => sessionStorage.clear());

  it('are counted once in a visit, and a failure is not told', async () => {
    const first = visit('/s/s1', { [POST('/view')]: { status: 500, body: { error: 'Broken.' } } });
    await waitFor(() => expect(first.api.to(POST('/view'))[0]?.body).toEqual({ kind: 'service', id: 's1' }));
    first.unmount();
    const again = visit('/s/s1');
    expect(await screen.findByRole('heading', { name: 'Haircut' })).toBeInTheDocument();
    expect(again.api.to(POST('/view'))).toHaveLength(0);
    expect(screen.queryByText('Broken.')).toBeNull();
    again.unmount();
    const other = visit('/e/yoga', { [GET('/events/yoga')]: eventFacts() });
    await waitFor(() => expect(other.api.to(POST('/view'))[0]?.body).toEqual({ kind: 'event', id: 'e1' }));
  });

  it('stand next to the bookings, for all pages or for one', async () => {
    const none = { average: 0, count: 0 };
    const report: Insights = {
      days: ['2027-03-01', '2027-03-02'], views: [3, 5], bookings: [1, 2], total: { views: 8, bookings: 3 }, rating: { average: 4.5, count: 2 },
      items: [{ kind: 'event', id: 'e1', name: 'Yoga', views: 6, bookings: 2, rating: { average: 4.5, count: 2 } }, { kind: 'service', id: 's9', name: '', views: 2, bookings: 1, rating: none }],
    };
    const path = `GET ${API}/insights`;
    const { api } = open(InsightsPage, 'insights', { [path]: ({ query }: { query: URLSearchParams }) => (query.has('item') ? { ...report, items: [], rating: none, total: { views: 6, bookings: 2 } } : report) });
    const table = within(await screen.findByRole('table', { name: 'Page by page' }));
    expect(table.getByText('4.5 of 5 (2)')).toBeInTheDocument();
    expect(table.getByText('Deleted')).toBeInTheDocument();
    expect(screen.getByText('2 ratings, of all time')).toBeInTheDocument();
    await pick('Days', 'The last 7 days');
    await waitFor(() => expect(api.to(path).at(-1)!.query.get('days')).toBe('7'));
    fireEvent.click(await screen.findByRole('button', { name: 'Yoga' }));
    expect(await screen.findByText('No page was opened or booked in these days.')).toBeInTheDocument();
    expect(Object.fromEntries(api.to(path).at(-1)!.query)).toEqual({ days: '7', item: 'e1' });
    await pick('Event or service', 'All');
    expect(await screen.findByRole('button', { name: 'Yoga' })).toBeInTheDocument();
  });
});
