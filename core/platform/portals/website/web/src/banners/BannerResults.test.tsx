import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, admin } from '../fixtures.ts';
import { BannerResults } from './BannerResults.tsx';

vi.setConfig({ testTimeout: 30_000 });

const figures = { impressions: 200, clicks: 9, linkClicks: 6, termsClicks: 2, closes: 3, ctr: 4.5 };
const strip = record({ title: 'Launch strip', placement: 'strip', text: 'First 3 months free', active: true, priority: 5, trackingId: 'TS-AB12CD' }, { id: 'b1' });
const banner = record({ title: 'Sale banner', placement: 'page', heading: 'Big sale', active: false, priority: 0, trackingId: 'PB-ZZ99YY' }, { id: 'b2' });
const picture = record({ title: 'Picture', placement: 'page', style: 'image', imageAlt: 'A sale', active: true, priority: 9999, trackingId: 'PB-PIC000' }, { id: 'b3' });
const unset = record({ title: 'Bare', placement: 'page', active: true, trackingId: 'PB-BARE00' }, { id: 'b4' });
const table = {
  days: 30,
  rows: [
    { banner: strip, kind: 'strip', sites: [], figures },
    { banner: banner, kind: 'page', sites: ['Main', 'Partners'], figures: { ...figures, impressions: 0, clicks: 0, ctr: 0 } },
    { banner: picture, kind: 'page', sites: ['Main'], figures },
    { banner: unset, kind: 'page', sites: [], figures },
  ],
};
const LIST = `GET ${API}/banners`;
const open = () => renderPage(<BannerResults title="Banner results" />, admin);

describe('Banner results', () => {
  it('lists every banner with its id, sites, state and what visitors did', async () => {
    mockApi({ [LIST]: table });
    open();
    const row = (await screen.findByText('Launch strip')).closest('tr')!;
    expect(within(row).getByText('TS-AB12CD')).toBeInTheDocument();
    expect(within(row).getByText('Top strip')).toBeInTheDocument();
    expect(within(row).getByText('First 3 months free')).toBeInTheDocument();
    expect(within(row).getByText('Every site')).toBeInTheDocument();
    expect(within(row).getByRole('switch', { name: 'Launch strip is on' })).toBeChecked();
    expect(within(row).getAllByRole('cell').map((c) => c.textContent).slice(5)).toEqual(['200', '9', '6', '2', '3', '4.5%']);
    const page = screen.getByText('Sale banner').closest('tr')!;
    expect(within(page).getByText('Main, Partners')).toBeInTheDocument();
    expect(within(page).getByText('Big sale')).toBeInTheDocument();
    expect(within(page).getByRole('switch', { name: 'Sale banner is on' })).not.toBeChecked();
    expect(within(page).getAllByRole('cell')[8]!.textContent).toBe('–');
    expect(within(screen.getByText('Picture').closest('tr')!).getByText('A sale')).toBeInTheDocument();
    expect(screen.getByText('Bare')).toBeInTheDocument();
  });

  it('counts over the period that is chosen', async () => {
    const api = mockApi({ [LIST]: table });
    open();
    await screen.findByText('Launch strip');
    expect(api.to(LIST)[0]!.query.get('days')).toBe('30');
    await userEvent.click(screen.getByRole('combobox', { name: 'Counted over' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Last 400 days' }));
    await vi.waitFor(() => expect(api.to(LIST).at(-1)!.query.get('days')).toBe('400'));
  });

  it('switches a banner and says so', async () => {
    const api = mockApi({ [LIST]: table, [`POST ${API}/banners/b2/enabled`]: banner });
    open();
    await userEvent.click(await screen.findByRole('switch', { name: 'Sale banner is on' }));
    expect(await screen.findByText('Sale banner is on')).toBeInTheDocument();
    expect(api.to(`POST ${API}/banners/b2/enabled`)[0]!.body).toEqual({ enabled: true });
    await vi.waitFor(() => expect(api.to(LIST).length).toBeGreaterThan(1));
  });

  it('switches a banner off and says so', async () => {
    mockApi({ [LIST]: table, [`POST ${API}/banners/b1/enabled`]: strip });
    open();
    await userEvent.click(await screen.findByRole('switch', { name: 'Launch strip is on' }));
    expect(await screen.findByText('Launch strip is off')).toBeInTheDocument();
  });

  it('says why a banner could not be moved', async () => {
    mockApi({ [LIST]: table, [`POST ${API}/banners/b1/priority`]: { status: 422, body: { error: 'Priority is 0 to 9999.' } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Move Launch strip up' }));
    expect(await screen.findByText('Priority is 0 to 9999.')).toBeInTheDocument();
  });

  it('says why a banner could not be switched', async () => {
    mockApi({ [LIST]: table, [`POST ${API}/banners/b2/enabled`]: { status: 422, body: { error: 'Write the heading.' } } });
    open();
    await userEvent.click(await screen.findByRole('switch', { name: 'Sale banner is on' }));
    expect(await screen.findByText('Write the heading.')).toBeInTheDocument();
  });

  it('moves a banner up or down one step, and stops at the ends', async () => {
    const api = mockApi({ [LIST]: table, [`POST ${API}/banners/b1/priority`]: strip, [`POST ${API}/banners/b4/priority`]: unset });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Move Launch strip up' }));
    await vi.waitFor(() => expect(api.to(`POST ${API}/banners/b1/priority`)[0]?.body).toEqual({ priority: 6 }));
    await userEvent.click(screen.getByRole('button', { name: 'Move Launch strip down' }));
    await vi.waitFor(() => expect(api.to(`POST ${API}/banners/b1/priority`)[1]?.body).toEqual({ priority: 4 }));
    expect(screen.getByRole('button', { name: 'Move Sale banner down' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Move Picture up' })).toBeDisabled();
    // A banner that never had a priority starts from 0.
    await userEvent.click(screen.getByRole('button', { name: 'Move Bare up' }));
    await vi.waitFor(() => expect(api.to(`POST ${API}/banners/b4/priority`)[0]?.body).toEqual({ priority: 1 }));
  });

  it('copies the tracking id', async () => {
    const write = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: write } });
    mockApi({ [LIST]: table });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Copy the tracking id of Launch strip' }));
    await vi.waitFor(() => expect(write).toHaveBeenCalledWith('TS-AB12CD'));
  });

  it('says so when there is no banner, and when the list cannot load', async () => {
    mockApi({ [LIST]: { days: 30, rows: [] } });
    const first = open();
    expect(await screen.findByText(/No top strip or page banner yet/)).toBeInTheDocument();
    first.unmount();
    mockApi({ [LIST]: { status: 500, body: { error: 'Banners are unavailable' } } });
    open();
    expect(await screen.findByText('Banners are unavailable')).toBeInTheDocument();
  });

  it('has the visitors choices on its second tab', async () => {
    mockApi({
      [LIST]: table,
      [`GET ${API}/consent`]: { days: 30, totals: { answers: 0, acceptAll: 0, rejectAll: 0, custom: 0, analytics: 0, marketing: 0 }, sites: [], recent: [] },
    });
    open();
    await screen.findByText('Launch strip');
    await userEvent.click(screen.getByRole('tab', { name: 'Visitor choices' }));
    expect(await screen.findByText('No site yet. Make one under Sites.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Banners' }));
    expect(await screen.findByText('Launch strip')).toBeInTheDocument();
  });
});
