import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Route, Routes, useLocation } from 'react-router-dom';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { jsonResponse, renderPage, sampleSessionValue as session } from '../testing.tsx';
import { definition } from '../test/fixtures.ts';
import { GlobalSearch } from './GlobalSearch.tsx';
import { SearchPage } from './SearchPage.tsx';
import { RecordOpener } from './RecordOpener.tsx';
import type { PortalAnswer, RecordHit } from './searchApi.ts';

const acme = session.orgs[0]!;

const hit = (over: Partial<RecordHit> = {}): RecordHit => ({
  module: 'deals', moduleName: 'Deals', singular: 'Deal', id: 'd1', title: 'Blue Cafe deal', matches: [{ field: 'name', label: 'Name', text: 'Blue Cafe deal' }],
  facts: ['Stage: New'], score: 90, updatedAt: '2026-12-01T00:00:00Z', section: 'deals', via: null, ...over,
});
const answer = (id: string, name: string, records: RecordHit[], pages: PortalAnswer['pages'] = []): PortalAnswer => ({ portal: { id, name }, query: 'blue', pages, records, modules: [], truncated: false });

type Handler = (url: URL, init: RequestInit) => Response | Promise<Response>;
/** The portals by host (`self` is the open one) and the answers of the open portal's other routes. */
function portals(handlers: Record<string, Handler>) {
  const calls: Array<{ host: string; path: string; method: string; body: unknown }> = [];
  vi.stubGlobal('fetch', vi.fn(async (input: string, init: RequestInit = {}) => {
    const url = new URL(String(input), 'http://localhost');
    const host = String(input).startsWith('/') ? 'self' : url.host;
    const method = (init.method ?? 'GET').toUpperCase();
    calls.push({ host, path: url.pathname, method, body: typeof init.body === 'string' ? JSON.parse(init.body) : null });
    const key = `${method} ${url.pathname}`;
    const handler = handlers[`${host} ${key}`] ?? handlers[host];
    return handler ? handler(url, init) : jsonResponse({ error: `No mock for ${host} ${key}` }, 404);
  }));
  return calls;
}

function Where() {
  const l = useLocation();
  return <output data-testid="where">{l.pathname}{l.search}</output>;
}

const sections = definition.sections;
const open = () => <><GlobalSearch session={session} org={acme} sections={sections} /><Routes><Route path="*" element={<Where />} /></Routes></>;

afterEach(() => { vi.unstubAllGlobals(); window.localStorage.clear(); });

describe('GlobalSearch', () => {
  it('opens from the header and from Ctrl+K, and shows where to go before anything is typed', async () => {
    portals({});
    renderPage(open(), { definition });
    await userEvent.click(screen.getAllByRole('button', { name: 'Search everything' })[0]!);
    const dialog = await screen.findByRole('dialog', { name: 'Search everything' });
    expect(within(dialog).getByRole('option', { name: /Deals/ })).toBeInTheDocument();
    expect(within(dialog).getByText('Other apps')).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
  });

  it('searches every portal and opens a record of the open portal on its own page, and one of another portal as a link', async () => {
    const calls = portals({
      self: () => jsonResponse(answer('crm', 'CRM', [hit()], [{ section: 'deals', label: 'Deals', group: null, module: 'deals', description: null, score: 40 }])),
      'hr.dashapp.cloud': () => jsonResponse(answer('hr', 'HR', [hit({ id: 'p1', title: 'Blue Meera', module: 'people', moduleName: 'People', section: 'people' })])),
    });
    renderPage(open(), { definition });
    await userEvent.click(screen.getAllByRole('button', { name: 'Search everything' })[0]!);
    const box = await screen.findByRole('combobox', { name: 'Search' });
    await userEvent.type(box, 'blue');
    const list = await screen.findByRole('listbox', { name: 'Results' });
    await waitFor(() => expect(within(list).getAllByRole('option').length).toBe(3));
    expect(calls.some((c) => c.host === 'hr.dashapp.cloud')).toBe(true);
    expect(await screen.findByText('2 records found.')).toBeInTheDocument();
    const other = within(list).getByRole('option', { name: /Blue Meera/ });
    expect(other).toHaveAttribute('href', 'https://hr.dashapp.cloud/o/acme/people?openRecord=people%3Ap1');
    // The first result is the page "Deals"; the arrow keys go on to the records; Enter opens the chosen one.
    await userEvent.keyboard('{ArrowDown}');
    expect(box).toHaveAttribute('aria-activedescendant', 'global-search-option-1');
    await userEvent.keyboard('{Enter}');
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/o/acme/deals?openRecord=deals%3Ad1'));
    expect(window.localStorage.getItem('dashapp.search.recent')).toContain('blue');
  });

  it('says so when nothing is found and names the portal that did not answer', async () => {
    portals({ self: () => jsonResponse(answer('crm', 'CRM', [])), 'hr.dashapp.cloud': () => jsonResponse({ error: 'x' }, 500) });
    renderPage(open(), { definition });
    await userEvent.click(screen.getAllByRole('button', { name: 'Search everything' })[0]!);
    await userEvent.type(await screen.findByRole('combobox', { name: 'Search' }), 'zzz');
    expect(await screen.findByText(/Nothing matches “zzz”/)).toBeInTheDocument();
    expect(screen.getByText('Did not answer in time: HR.')).toBeInTheDocument();
    // Enter with no result goes to the page with every result.
    await userEvent.keyboard('{Enter}');
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/o/acme/global-search?q=zzz'));
  });

  it('answers a question with the AI, from the records of every portal, and names the ones it used', async () => {
    const calls = portals({
      self: () => jsonResponse(answer('crm', 'CRM', [hit()])),
      'hr.dashapp.cloud': () => jsonResponse(answer('hr', 'HR', [hit({ id: 'p1', title: 'Meera', module: 'people', moduleName: 'People' })])),
      'self POST /api/o/acme/search/ask': () => jsonResponse({ answer: 'Blue Cafe has one deal [1].', sources: [0], followUps: ['Who owns it?'] }),
    });
    renderPage(open(), { definition });
    await userEvent.click(screen.getAllByRole('button', { name: 'Search everything' })[0]!);
    await userEvent.click(await screen.findByRole('button', { name: 'Ask AI' }));
    await userEvent.type(screen.getByRole('combobox', { name: 'Question' }), 'Which deals does the blue cafe have?{Enter}');
    expect(await screen.findByTestId('ai-answer')).toHaveTextContent('Blue Cafe has one deal [1].');
    expect(screen.getByRole('link', { name: /Source 1/ })).toBeInTheDocument();
    // The portals were asked with the words of the question (any of them), then the AI with what they found.
    const asked = calls.find((c) => c.path.endsWith('/search/ask'))!;
    expect((asked.body as { results: unknown[] }).results).toHaveLength(2);
    expect(calls.find((c) => c.host === 'self' && c.path.endsWith('/search') && c.method === 'GET')).toBeDefined();
    // A follow-up question asks again.
    await userEvent.click(screen.getByRole('button', { name: 'Who owns it?' }));
    await waitFor(() => expect(calls.filter((c) => c.path.endsWith('/search/ask')).length).toBe(2));
  });

  it('shows what was found when the AI cannot answer, and says when there is nothing to answer from', async () => {
    portals({
      self: () => jsonResponse(answer('crm', 'CRM', [hit()])),
      'hr.dashapp.cloud': () => jsonResponse(answer('hr', 'HR', [])),
      'self POST /api/o/acme/search/ask': () => jsonResponse({ error: 'No AI provider is set up.' }, 502),
    });
    renderPage(open(), { definition });
    await userEvent.click(screen.getAllByRole('button', { name: 'Search everything' })[0]!);
    await userEvent.click(await screen.findByRole('button', { name: 'Ask AI' }));
    await userEvent.type(screen.getByRole('combobox', { name: 'Question' }), 'blue cafe deals');
    await userEvent.click(screen.getByRole('button', { name: 'Ask' }));
    expect(await screen.findByText(/The AI could not answer: No AI provider is set up\./)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Blue Cafe deal/ })).toBeInTheDocument();
    // Another mode starts again.
    await userEvent.click(screen.getByRole('button', { name: 'Search' }));
    expect(screen.queryByText(/The AI could not answer/)).not.toBeInTheDocument();
  });

  it('does not call the AI when no record fits the question', async () => {
    const calls = portals({ self: () => jsonResponse(answer('crm', 'CRM', [])), 'hr.dashapp.cloud': () => jsonResponse(answer('hr', 'HR', [])) });
    renderPage(open(), { definition });
    await userEvent.click(screen.getAllByRole('button', { name: 'Search everything' })[0]!);
    await userEvent.click(await screen.findByRole('button', { name: 'Ask AI' }));
    await userEvent.type(screen.getByRole('combobox', { name: 'Question' }), 'anything about unicorns{Enter}');
    expect(await screen.findByText(/No record in any portal fits this question/)).toBeInTheDocument();
    expect(calls.some((c) => c.path.endsWith('/search/ask'))).toBe(false);
  });

  it('offers recent searches and the Intel portal, and clears the recent ones', async () => {
    portals({});
    window.localStorage.setItem('dashapp.search.recent', JSON.stringify(['blue']));
    const withIntel = { ...session, apps: [...session.apps, { id: 'intel', name: 'Intel', group: 'product', summary: 'Ask', url: 'https://intel.dashapp.cloud' }], orgs: [{ ...acme, portals: ['crm', 'hr', 'intel'] }] };
    renderPage(<GlobalSearch session={withIntel} org={withIntel.orgs[0]!} sections={sections} />, { definition, session: withIntel });
    await userEvent.click(screen.getAllByRole('button', { name: 'Search everything' })[0]!);
    expect(await screen.findByRole('link', { name: 'Research deeper in Intel' })).toHaveAttribute('href', 'https://intel.dashapp.cloud/o/acme');
    await userEvent.click(screen.getByRole('button', { name: 'blue' }));
    expect(screen.getByRole('combobox', { name: 'Search' })).toHaveValue('blue');
    await userEvent.click(screen.getByRole('button', { name: 'Clear' }));
    expect(screen.getByRole('combobox', { name: 'Search' })).toHaveValue('');
    await userEvent.click(screen.getByRole('button', { name: 'Clear recent' }));
    expect(screen.queryByRole('group', { name: 'Recent searches' })).not.toBeInTheDocument();
  });
});

describe('SearchPage', () => {
  it('lists every result by portal, marks the words and narrows to one portal', async () => {
    portals({
      self: () => jsonResponse(answer('crm', 'CRM', [hit()])),
      'hr.dashapp.cloud': () => jsonResponse(answer('hr', 'HR', [hit({ id: 'p1', title: 'Blue Meera', via: 'Blue Cafe' })])),
    });
    renderPage(<SearchPage />, { definition, path: '/o/acme/global-search?q=blue' });
    expect(await screen.findByRole('heading', { name: 'CRM' })).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: 'HR' })).toBeInTheDocument();
    expect(screen.getAllByText('Blue', { selector: 'mark' }).length).toBeGreaterThan(0);
    await userEvent.click(screen.getByRole('button', { name: 'HR (1)' }));
    expect(screen.queryByRole('heading', { name: 'CRM' })).not.toBeInTheDocument();
    expect(screen.getByText(/linked to Blue Cafe/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All' }));
    expect(screen.getByRole('heading', { name: 'CRM' })).toBeInTheDocument();
  });

  it('says what to do before there is a query, and when nothing matches', async () => {
    portals({ self: () => jsonResponse(answer('crm', 'CRM', [])), 'hr.dashapp.cloud': () => jsonResponse(answer('hr', 'HR', [])) });
    renderPage(<SearchPage />, { definition, path: '/o/acme/global-search' });
    expect(screen.getByText('Type at least 2 letters to search.')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: 'Search' }), 'zzz');
    expect(await screen.findByText(/Nothing matches “zzz” in any portal/)).toBeInTheDocument();
  });
});

describe('RecordOpener', () => {
  const deal = { id: 'd1', values: { name: 'Blue Cafe deal', stage: 'new' }, createdAt: '', updatedAt: '', createdBy: '', updatedBy: '', version: 1, deletedAt: null, source: null };

  it('opens the record the address names, above the page', async () => {
    portals({ 'self GET /api/o/acme/m/deals/d1': () => jsonResponse(deal) });
    renderPage(<RecordOpener />, { definition, path: '/o/acme/deals?openRecord=deals%3Ad1' });
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
    expect(screen.getByDisplayValue('Blue Cafe deal')).toBeInTheDocument();
  });

  it('tells when the record cannot be opened, and does nothing without an address', async () => {
    portals({ 'self GET /api/o/acme/m/deals/gone': () => jsonResponse({ error: 'Not found' }, 404) });
    renderPage(<><RecordOpener /><Where /></>, { definition, path: '/o/acme/deals?openRecord=deals%3Agone' });
    await waitFor(() => expect(screen.getByTestId('where')).not.toHaveTextContent('openRecord'));
    expect(screen.getByTestId('where')).toHaveTextContent('/o/acme/deals');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('refuses an address that names no module of this portal', async () => {
    portals({});
    renderPage(<><RecordOpener /><Where /></>, { definition, path: '/o/acme?openRecord=nope%3A1' });
    await waitFor(() => expect(screen.getByTestId('where')).not.toHaveTextContent('openRecord'));
  });
});
