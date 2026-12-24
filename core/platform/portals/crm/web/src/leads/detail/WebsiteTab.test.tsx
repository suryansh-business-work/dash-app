import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import type { WebsitePage } from './tabsApi.ts';
import { WebsiteTab } from './WebsiteTab.tsx';

vi.setConfig({ testTimeout: 30_000 });

const L = `${CRM}/leads/l1`;
let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => window.removeEventListener('dashapp:notify', onToast));
const toasted = (message: string) => waitFor(() => expect(toasts).toContain(message));

const page = (over: Partial<WebsitePage> = {}): WebsitePage => ({
  id: 'p1', lead: 'l1', url: 'https://blue.in/', title: null, status: 'DISCOVERED', httpStatus: null, contentText: null, contentChars: 0, error: null,
  fetchedAt: null, createdAt: '2026-12-10T10:00:00Z', updatedAt: '2026-12-10T10:00:00Z', ...over,
});
const limit = { min: 1, max: 200, initial: 20 };

describe('Website tab', () => {
  it('finds the addresses on the website and keeps the picked ones', async () => {
    const E = `${L}/website-emails`;
    const api = mockApi({
      [`GET ${L}/website-pages`]: { website: 'blue.in', pages: [], unfetched: 0, limit },
      [`GET ${E}`]: { status: 400, body: { error: 'This website could not be opened.' } },
      [`PUT ${E}`]: { status: 409, body: { error: 'Somebody else changed it.' } },
    });
    const changed = vi.fn();
    renderPage(<WebsiteTab leadId="l1" mapQuery="" onChanged={changed} />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Find emails' }));
    const dialog = await screen.findByRole('dialog', { name: 'Emails on the website' });
    expect(await within(dialog).findByText('This website could not be opened.')).toBeInTheDocument();
    api.set(`GET ${E}`, { pages: 1, closed: 0, emails: [] });
    await userEvent.click(within(dialog).getByRole('button', { name: /again/i }));
    expect(await within(dialog).findByText('No email address was found.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    api.set(`GET ${E}`, { pages: 3, closed: 1, emails: [{ email: 'a@blue.in', page: 'https://blue.in/', known: true }, { email: 'b@blue.in', page: 'https://blue.in/contact', known: false }] });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Find emails' }));
    expect(await screen.findByText('Pages read: 3. Pages the website keeps closed to programs: 1.')).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: /a@blue.in/ })).toBeDisabled();
    const other = screen.getByRole('checkbox', { name: /b@blue.in/ });
    await userEvent.click(other);
    await userEvent.click(other);
    expect(screen.getByRole('button', { name: 'Save the picked' })).toBeDisabled();
    await userEvent.click(other);
    await userEvent.click(screen.getByRole('button', { name: 'Save the picked' }));
    await toasted('Somebody else changed it.');
    api.set(`PUT ${E}`, { added: ['b@blue.in'] });
    await userEvent.click(screen.getByRole('button', { name: 'Save the picked' }));
    await waitFor(() => expect(changed).toHaveBeenCalled());
    expect(api.to(`PUT ${E}`).at(-1)!.body).toEqual({ emails: ['b@blue.in'] });
  });

  it('fetches one page, views empty content, re-fetches it and keeps pages the delete did not remove', async () => {
    const fetched = page({ id: 'p2', url: 'https://blue.in/menu', status: 'FETCHED', fetchedAt: '2026-12-11T10:00:00Z' });
    const api = mockApi({
      [`GET ${L}/website-pages`]: { website: 'https://blue.in', pages: [page(), fetched, page({ id: 'p3', url: 'https://blue.in/x', status: 'ERROR', error: 'HTTP 500' }), page({ id: 'p4', url: 'https://blue.in/y', status: 'ERROR' })], unfetched: 3, limit },
      [`POST ${CRM}/website-pages/p1/fetch`]: page({ status: 'FETCHED' }),
      [`POST ${CRM}/website-pages/p3/fetch`]: page({ id: 'p3', status: 'ERROR' }),
      [`POST ${CRM}/website-pages/p2/fetch`]: { ...fetched, title: 'Menu', contentText: 'Coffee 120' },
      [`DELETE ${CRM}/website-pages/p1`]: { status: 500, body: { error: 'Could not delete.' } },
    });
    renderPage(<WebsiteTab leadId="l1" mapQuery="" onChanged={() => undefined} />, { session: member, definition });
    expect(await screen.findByRole('link', { name: 'https://blue.in' })).toHaveAttribute('href', 'https://blue.in');
    expect(screen.queryByRole('heading', { name: 'Location' })).not.toBeInTheDocument();
    expect(screen.getAllByText('Error')).toHaveLength(2);
    expect(screen.getByText('HTTP 500')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Fetch content of https://blue.in/' }));
    await toasted('Content fetched.');
    await userEvent.click(screen.getByRole('button', { name: 'Fetch content of https://blue.in/x' }));
    await toasted('The page could not be read.');

    await userEvent.click(screen.getByRole('button', { name: 'View content of https://blue.in/menu' }));
    let dialog = await screen.findByRole('dialog', { name: 'https://blue.in/menu' });
    expect(within(dialog).getByText('No content was extracted from this page.')).toBeInTheDocument();
    expect(within(dialog).getByText(/^0 characters extracted · /)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Re-fetch content' }));
    dialog = await screen.findByRole('dialog', { name: 'Menu' });
    expect(await within(dialog).findByText('Coffee 120')).toBeInTheDocument();

    api.set(`POST ${CRM}/website-pages/p2/fetch`, { status: 502, body: { error: 'The site did not answer.' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Re-fetch content' }));
    await toasted('The site did not answer.');
    expect(screen.getByRole('dialog', { name: 'Menu' })).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Delete https://blue.in/' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete page?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${CRM}/website-pages/p1`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Delete https://blue.in/' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await toasted('Could not delete.');
  });

  it('fetches all quietly even when a page fails, and finds one page', async () => {
    const api = mockApi({
      [`GET ${L}/website-pages`]: { website: 'blue.in', pages: [page(), page({ id: 'p2', url: 'https://blue.in/a' })], unfetched: 2, limit },
      [`POST ${CRM}/website-pages/p1/fetch`]: { status: 500, body: { error: 'Boom' } },
      [`POST ${CRM}/website-pages/p2/fetch`]: page({ id: 'p2', status: 'FETCHED' }),
      [`POST ${L}/website-pages`]: { discovered: 1, saved: 1, pages: [] },
    });
    renderPage(<WebsiteTab leadId="l1" mapQuery="" onChanged={() => undefined} />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Fetch all (2)' }));
    await toasted('Fetched every page.');
    expect(toasts).not.toContain('Boom');
    expect(api.to(`POST ${CRM}/website-pages/p2/fetch`)).toHaveLength(1);

    await userEvent.click(screen.getByRole('button', { name: 'Scrape pages' }));
    let dialog = await screen.findByRole('dialog', { name: 'Scrape website pages' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Scrape pages' }));
    dialog = await screen.findByRole('dialog', { name: 'Scrape website pages' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Scrape pages' }));
    await toasted('Found 1 page, 1 new.');
    expect(api.to(`POST ${L}/website-pages`)[0]!.body).toEqual({ limit: 20 });
  });

  it('reports a page that could not be fetched', async () => {
    mockApi({
      [`GET ${L}/website-pages`]: { website: 'blue.in', pages: [page()], unfetched: 1, limit },
      [`POST ${CRM}/website-pages/p1/fetch`]: { status: 500, body: { error: 'Fetch failed.' } },
    });
    renderPage(<WebsiteTab leadId="l1" mapQuery="" onChanged={() => undefined} />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Fetch content of https://blue.in/' }));
    await toasted('Fetch failed.');
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${L}/website-pages`]: { status: 500, body: { error: 'Pages are down.' } } });
    renderPage(<WebsiteTab leadId="l1" mapQuery="" onChanged={() => undefined} />, { session: member, definition });
    expect(await screen.findByText('Pages are down.')).toBeInTheDocument();
  });
});
