import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import type { SiteLanguages, SiteText } from '../api.ts';
import { admin, API, M, member, page, site } from '../fixtures.ts';
import { Sites } from './Sites.tsx';

const AT = `${API}/sites/s1/languages`;
const JOBS = `GET ${API}/jobs`;
const answer = (more: Partial<SiteLanguages> = {}): SiteLanguages => ({
  main: { language: 'en', name: 'English' },
  markets: [
    { market: 'de-at', name: 'Deutsch (AT)', path: '/de-at', url: 'https://acme.com/de-at' },
    { market: 'en-in', name: 'English (IN)', path: '/en-in', url: null },
  ],
  languages: [{ language: 'de', name: 'German', translated: 1, byPeople: 1, missing: 29 }],
  texts: 30, lookedAt: '2026-12-24T10:00:00Z', auto: false, ...more,
});
const text = (more: Partial<SiteText> = {}): SiteText => ({ id: 'h1', text: 'About us', path: '/', translation: null, by: null, at: null, ...more });
const texts = (items: SiteText[], total = items.length) => ({ items, total, page: 1, pageSize: 25 });
const job = (more: object = {}) => ({
  id: 'j1', kind: 'translate-site', label: 'Translate the site Acme', url: '', status: 'running', total: 29, succeeded: 0, failed: 0, percent: 0, failures: [], stats: {},
  params: { site: 's1' }, result: null, errorMessage: '', startedBy: 'a@acme.com', retryOf: null, createdAt: '2026-12-24T10:00:00Z', updatedAt: '2026-12-24T10:00:00Z',
  finishedAt: null, dismissed: false, mine: true, canCancel: true, ...more,
});
const base = { [`GET ${M('sites')}`]: page([site]), [JOBS]: page([]), [`GET ${AT}/de`]: texts([text()]) };
const open = (who = admin) => renderPage(<Sites title="Sites" />, { ...who, path: '/o/acme?site=s1&tab=languages' });
const press = (name: string) => userEvent.click(screen.getByRole('button', { name }));
const choose = async (box: string, option: string) => {
  await userEvent.click(screen.getByRole('combobox', { name: box }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

it('shows how much is translated and keeps what a person writes', async () => {
  const api = mockApi({ ...base, [`GET ${AT}`]: answer(), [`GET ${AT}/de`]: texts([text()], 30), [`PUT ${AT}/de/h1`]: text() });
  open();
  const german = within(await screen.findByRole('region', { name: 'Deutsch (AT)' }));
  expect(german.getByText('1 of 30')).toBeInTheDocument();
  expect(german.getByText('1 text written by people')).toBeInTheDocument();
  expect(german.getByRole('link')).toHaveAttribute('href', 'https://acme.com/de-at');
  expect(within(screen.getByRole('region', { name: 'English (IN)' })).getByText('Complete')).toBeInTheDocument();
  expect(screen.getByText(/30 texts on the live pages, read/)).toBeInTheDocument();

  const row = within(await screen.findByRole('article', { name: 'About us' }));
  expect(row.getByText('On /')).toBeInTheDocument();
  expect(row.getByRole('button', { name: 'Save' })).toBeDisabled();
  await userEvent.type(row.getByLabelText('Translation'), 'Über uns');
  api.set(`GET ${AT}/de`, texts([text({ translation: 'Über uns', by: 'ravi@acme.com', at: '2026-12-24T11:00:00Z' }), text({ id: 'h2', text: 'Jobs', translation: 'Stellen', by: 'ai', at: '2026-12-24T11:00:00Z' })], 30));
  await userEvent.click(row.getByRole('button', { name: 'Save' }));
  expect(await screen.findByText('Saved. Visitors see it now.')).toBeInTheDocument();
  expect(api.to(`PUT ${AT}/de/h1`)[0]!.body).toEqual({ translation: 'Über uns' });
  expect(await screen.findByText(/On \/\. By ravi@acme\.com/)).toBeInTheDocument();
  expect(screen.getByText(/On \/\. By AI/)).toBeInTheDocument();

  await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
  await waitFor(() => expect(api.to(`GET ${AT}/de`).at(-1)!.query.get('page')).toBe('2'));
  await choose('Show', 'All');
  await userEvent.type(screen.getByLabelText('Search texts'), 'us');
  await waitFor(() => expect(api.to(`GET ${AT}/de`).at(-1)!.query.toString()).toBe('state=&q=us&page=1'));

  // Emptied, the text is shown as it was written; a refused save keeps what was typed.
  const about = within(await screen.findByRole('article', { name: 'About us' }));
  await userEvent.clear(about.getByLabelText('Translation'));
  api.set(`PUT ${AT}/de/h1`, { status: 404, body: { error: 'This text is no longer on the site.' } });
  await userEvent.click(about.getByRole('button', { name: 'Save' }));
  expect(await screen.findByText('This text is no longer on the site.')).toBeInTheDocument();
  api.set(`PUT ${AT}/de/h1`, text());
  await userEvent.click(about.getByRole('button', { name: 'Save' }));
  expect(await screen.findByText('The text is shown as it was written.')).toBeInTheDocument();
});

it('lets AI translate what is missing and shows the new numbers when it is done', async () => {
  const api = mockApi({ ...base, [`GET ${AT}`]: answer({ auto: true }), [`POST ${AT}/translate`]: { status: 201, body: job() }, [`POST ${API}/jobs/j1/cancel`]: job({ status: 'cancelled', canCancel: false }) });
  open();
  expect(await screen.findByText(/AI translates new texts by itself/)).toBeInTheDocument();
  await press('Translate with AI');
  await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Translate' }));
  expect(await screen.findByText('Translate the site Acme')).toBeInTheDocument();
  expect(await screen.findByRole('button', { name: 'Translate with AI' })).toBeDisabled();
  api.set(`GET ${AT}`, answer({ languages: [{ language: 'de', name: 'German', translated: 30, byPeople: 0, missing: 0 }] }));
  await userEvent.click(screen.getByRole('button', { name: /Cancel/ }));
  expect(await screen.findAllByText('Complete')).toHaveLength(2);
  expect(screen.getByRole('button', { name: 'Translate with AI' })).toBeDisabled();
});

it('reads the pages first, which any member may do', async () => {
  const api = mockApi({ ...base, [JOBS]: page([job({ params: null }), job({ id: 'j2', params: { site: 's2' } })]), [`GET ${AT}`]: answer({ lookedAt: null, texts: 0 }), [`GET ${AT}/de`]: texts([]), [`POST ${AT}/look`]: { status: 500, body: { error: 'Try again later.' } } });
  open(member);
  expect(await screen.findByText('Read the pages first.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Translate with AI' })).not.toBeInTheDocument();
  await press('Read the pages again');
  expect(await screen.findByText('Try again later.')).toBeInTheDocument();
  api.set(`POST ${AT}/look`, answer());
  api.set(`GET ${AT}`, answer());
  await press('Read the pages again');
  expect(await screen.findByText('No texts here.')).toBeInTheDocument();
});

it('says what to do without another language', async () => {
  const api = mockApi({ ...base, [`GET ${AT}`]: answer({ markets: [], languages: [] }) });
  const first = open();
  expect(await screen.findByText(/This site is in English only/)).toBeInTheDocument();
  first.unmount();
  api.set(`GET ${AT}`, answer({ languages: [] }));
  open();
  expect(await screen.findByText(/nothing to translate/)).toBeInTheDocument();
});
