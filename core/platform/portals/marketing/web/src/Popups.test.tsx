import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member } from './fixtures.ts';
import { choose } from './planner/fixtures.ts';
import { PopupCard } from './Popups.tsx';

// Charts need a real canvas; the page tests check the figures around them.
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), TrendChart: ({ title }: { title: string }) => <h3>{title}</h3> }));

const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const count = (key: string, more: object = {}) => ({ key, people: 10, shown: 14, clicked: 3, closed: 5, clickRate: 30, closeRate: 50, ...more });
const sale = record({ title: 'Winter sale', kind: 'popup', body: 'Half price', device: 'phone', image: { id: 'f1' }, ctaLabel: 'Shop', ctaUrl: 'https://acme.com/sale' }, { id: 'n1' });
const plain = record({ title: 'We moved', kind: 'in-app', device: 'any', closeButton: false }, { id: 'n2' });
/** The same route gives the pop-ups and the in-app messages: the filter in the query says which. */
const lists = (popups: unknown, inApp: unknown) => ({ [`GET ${API}/m/notifications`]: (call: { query: URLSearchParams }) => (call.query.get('f.kind') === 'popup' ? popups : inApp) });

describe('Pop-ups and in-app messages', () => {
  it('shows a pop-up on its screen with what people did', async () => {
    mockApi({
      ...lists(page([sale]), page([plain])),
      [`GET ${API}/popups/n1/report`]: { id: 'n1', title: 'Winter sale', total: count('all'), days: [count('2026-12-01')], devices: [count('phone')], platforms: [count('web', { clicked: 1, clickRate: 10 })] },
      [`GET ${API}/popups/n2/report`]: { id: 'n2', title: 'We moved', total: null, days: [], devices: [], platforms: [] },
    });
    renderPage(<PopupCard />, { definition, session: member });
    const phone = await screen.findByRole('group', { name: 'Preview on a phone' });
    expect(within(phone).getByText('Half price')).toBeInTheDocument();
    expect(within(phone).getByRole('img', { name: 'Winter sale' })).toHaveAttribute('src', expect.stringContaining('f1'));
    expect(within(phone).getByText('Shop')).toBeInTheDocument();
    expect(screen.getByText('The button opens https://acme.com/sale')).toBeInTheDocument();
    expect(await screen.findByText('Shown 14 times')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'By device' })).getByText('3 (30%)')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'By platform' })).getByText('Browsers')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Tablet' }));
    expect(screen.getByText('It does not show here: it is for a phone only.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Tablet' }));
    expect(screen.getByRole('group', { name: 'Preview on a tablet' })).toBeInTheDocument();

    await choose('Message', 'We moved');
    expect(await screen.findByText('Nobody has seen it yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Computer' }));
    const computer = screen.getByRole('group', { name: 'Preview on a computer' });
    expect(within(computer).getByText('We moved')).toBeInTheDocument();
    expect(within(computer).queryByLabelText('Close button')).toBeNull();
  });

  it('says when there is none, and when the list or the report cannot load', async () => {
    const api = mockApi(lists({ status: 500, body: { error: 'Lists are away' } }, page([])));
    renderPage(<PopupCard />, { definition, session: member });
    expect(await screen.findByText('Lists are away')).toBeInTheDocument();
    api.set(`GET ${API}/m/notifications`, page([]));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText(/Make a pop-up or an in-app message below/)).toBeInTheDocument();
  });

  it('says when the report cannot load', async () => {
    mockApi({ ...lists(page([sale]), page([])), [`GET ${API}/popups/n1/report`]: { status: 500, body: { error: 'Counting is away' } } });
    renderPage(<PopupCard />, { definition, session: member });
    expect(await screen.findByText('Counting is away')).toBeInTheDocument();
  });
});
