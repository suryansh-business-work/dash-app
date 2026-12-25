import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { definition, member, owner } from '../fixtures.ts';
import { choose, dismiss } from '../planner/fixtures.ts';
import { series } from './CompetitorPage.tsx';
import { Competitors } from './Competitors.tsx';
import { board, detail, rival, scores, suggestion, us } from './fixtures.ts';

vi.mock('react-chartjs-2', () => ({ Line: () => <div />, Bar: () => <div />, Doughnut: () => <div /> }));

const API = '/api/o/acme/competitors';
const SETUP = '/api/o/acme/competitor-settings';
const FOUND = '/api/o/acme/competitor-candidates';
const SUGGESTIONS = '/api/o/acme/competitor-suggestions';
const show = (session = owner, path = '/o/acme') => renderPage(<Competitors title="Competitors" />, { definition, session, path });
const tab = async (name: RegExp) => userEvent.click(await screen.findByRole('tab', { name }));
const press = async (name: string | RegExp) => userEvent.click(await screen.findByRole('button', { name }));
const setup = { weights: { reach: 5, engagement: 5, activity: 3, growth: 4, reputation: 4, web: 2 }, auto: true, refreshDays: 7, what: 'cafes', area: 'Pune', connected: ['places', 'maps'] };

describe('the comparison', () => {
  it('shows who does best, part by part, and what changed', async () => {
    mockApi({ [`GET ${API}`]: board(), [`GET ${API}/c1`]: detail() });
    show(member);
    expect(await screen.findByText('2 of 2')).toBeInTheDocument();
    expect(screen.getByText(formatDateTime('2026-12-10T10:00:00Z'))).toBeInTheDocument();
    for (const text of ['Blue Cafe: 2% more followers', 'Acme: 3% fewer followers', 'Blue Cafe: rating went from 4.1 to 4.4', 'Blue Cafe: 1 new page on its website']) {
      expect(screen.getByText(text)).toBeInTheDocument();
    }
    expect(within(screen.getByRole('table', { name: 'Scores part by part' })).getByText('Blue Cafe')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add a competitor' })).not.toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: 'Settings' })).not.toBeInTheDocument();
    await press('Blue Cafe');
    expect(await screen.findByRole('heading', { level: 1, name: 'Blue Cafe' })).toBeInTheDocument();
    await press('Back to all competitors');
    await tab(/All competitors/);
    await userEvent.click(await screen.findByText('Red Cafe'));
    expect(await screen.findByText('No mock for GET /api/o/acme/competitors/c2')).toBeInTheDocument();
  }, 20_000);

  it('says what is missing and lets an admin add businesses', async () => {
    const api = mockApi({ [`GET ${API}`]: { status: 500, body: { error: 'Down' } } });
    show();
    expect(await screen.findByText('Down')).toBeInTheDocument();
    api.set(`GET ${API}`, board({ items: [], own: null, changes: [], refreshedAt: null }));
    await press('Try again');
    expect(await screen.findByText(/No competitors yet/)).toBeInTheDocument();

    api.set(`POST ${API}`, { status: 422, body: { error: 'Check the highlighted fields.', fields: { name: 'Two have this name' } } });
    await press('Add a competitor');
    const box = await screen.findByRole('dialog', { name: 'Add a competitor' });
    await press('Add an account');
    await press('Save');
    expect(await within(box).findByText('Give the name')).toBeInTheDocument();
    expect(within(box).getByText('Write the account')).toBeInTheDocument();
    await choose('Network 1', 'YouTube', box);
    await press('Add an account');
    await userEvent.type(within(box).getByLabelText('Name or link 1'), 'green');
    await press('Remove Account 2');
    await userEvent.type(within(box).getByLabelText('Name'), 'Green');
    await press('Save');
    expect(await within(box).findByText('Two have this name')).toBeInTheDocument();
    api.set(`POST ${API}`, rival({ id: 'c9', name: 'Green' }));
    api.set(`GET ${API}/c9`, detail({ competitor: rival({ id: 'c9', name: 'Green' }) }));
    await press('Save');
    expect(await screen.findByRole('heading', { level: 1, name: 'Green' })).toBeInTheDocument();
    expect(api.to(`POST ${API}`).at(-1)!.body).toMatchObject({ name: 'Green', own: false, status: 'active', accounts: [{ network: 'youtube', handle: 'green' }] });

    api.set(`GET ${API}`, board({ items: [rival({ rank: null, score: null })], own: null, changes: [], refreshedAt: null }));
    await press('Back to all competitors');
    expect(await screen.findByText(/No figures yet. Open a competitor/)).toBeInTheDocument();
    expect(screen.getByText('Never')).toBeInTheDocument();
    await press('Add your own business');
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Add your own business');
    await userEvent.type(await screen.findByLabelText('Name'), 'Acme');
    await press('Save');
    await waitFor(() => expect(api.to(`POST ${API}`).at(-1)!.body).toMatchObject({ name: 'Acme', own: true }));
  }, 30_000);
});

describe('one competitor', () => {
  it('shows its scores, figures, pages, analysis and suggestions', async () => {
    const api = mockApi({ [`GET ${API}/c1`]: { status: 404, body: { error: 'Gone' } } });
    show(member, '/o/acme?competitor=c1');
    expect(await screen.findByText('Gone')).toBeInTheDocument();
    api.set(`GET ${API}/c1`, detail({ competitor: rival({ problem: 'Web search: no quota' }) }));
    await press('Try again');
    expect(await screen.findByText(/The last refresh had a problem. Web search: no quota/)).toBeInTheDocument();
    expect(screen.getByText('2% in 30 days')).toBeInTheDocument();
    expect(screen.getByText('100 ratings')).toBeInTheDocument();
    expect(screen.getByText('X: @blue')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open its website' })).toHaveAttribute('href', 'https://blue.example.com');
    expect(screen.queryByRole('button', { name: 'Refresh now' })).not.toBeInTheDocument();
    await tab(/^Figures/);
    expect((await screen.findAllByText('Followers')).length).toBe(2);
    await tab(/^Pages/);
    expect(await screen.findByRole('link', { name: 'Menu' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'https://blue.example.com/about' })).toBeInTheDocument();
    await tab(/^AI analysis/);
    expect(await screen.findByText('Strong on photos.')).toBeInTheDocument();
    expect(screen.getByText('Your chance')).toBeInTheDocument();
    expect(screen.queryByText('Where it is weak')).not.toBeInTheDocument();
    await tab(/^Suggestions/);
    expect(await screen.findByText('They post daily.')).toBeInTheDocument();
  }, 20_000);

  it('shows an empty own business', async () => {
    mockApi({ [`GET ${API}/me`]: detail({ competitor: { ...us, rank: null, score: null, parts: scores(null) }, own: scores(60), figures: [], pages: [], analyses: [], suggestions: [] }) });
    show(owner, '/o/acme?competitor=me');
    expect(await screen.findByText('Your own business')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Analyse with AI' })).not.toBeInTheDocument();
    await tab(/^Figures/);
    expect(await screen.findByText(/No figures yet/)).toBeInTheDocument();
    await tab(/^Pages/);
    expect(await screen.findByText('Add its website first.')).toBeInTheDocument();
    await tab(/^Website/);
    expect(await screen.findByText('Add its website first.')).toBeInTheDocument();
    await tab(/^AI analysis/);
    expect(await screen.findByText(/No analysis yet/)).toBeInTheDocument();
    await tab(/^Suggestions/);
    expect(await screen.findByText(/No suggestions here/)).toBeInTheDocument();
  });

  it('refreshes, analyses, edits and deletes', async () => {
    const api = mockApi({
      [`GET ${API}`]: board(),
      [`GET ${API}/c1`]: detail({ pages: [], own: null }),
      [`POST ${API}/c1/refresh`]: { status: 422, body: { error: 'Connect a search' } },
      [`POST ${API}/c1/analyse`]: { status: 422, body: { error: 'No AI' } },
      [`PUT ${API}/c1`]: rival(),
    });
    show(owner, '/o/acme?competitor=c1&selectedtab=pages');
    expect(await screen.findByText(/No pages yet/)).toBeInTheDocument();
    await press('Refresh now');
    await dismiss('Connect a search');
    api.set(`POST ${API}/c1/refresh`, detail({ steps: [{ label: 'Places search', ok: true, detail: '4.4 stars' }, { label: 'Web search', ok: false, detail: 'No quota' }] }));
    await press('Refresh now');
    expect(await screen.findByText('Places search: 4.4 stars')).toBeInTheDocument();
    expect(screen.getByText('Web search: No quota')).toBeInTheDocument();
    await press('Analyse with AI');
    await dismiss('No AI');
    api.set(`POST ${API}/c1/analyse`, detail());
    await press('Analyse with AI');
    await dismiss('The analysis is ready.');

    await press('Edit');
    const box = await screen.findByRole('dialog', { name: 'Edit Blue Cafe' });
    await choose('Status', 'Paused', box);
    await press('Save');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${API}/c1`)[0]!.body).toMatchObject({ status: 'paused', rev: 3, own: false });
    await press('Edit');
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await press('Delete');
    await press('Cancel');
    api.set(`POST ${API}/c1/remove`, { status: 500, body: { error: 'Not now' } });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await dismiss('Not now');
    api.set(`POST ${API}/c1/remove`, {});
    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByRole('tab', { name: 'Comparison' })).toBeInTheDocument();
  }, 30_000);

  it('checks its website next to ours', async () => {
    const check = { key: 'title', label: 'Title', ok: true, own: null, advice: 'Give the page a title.' };
    const site = { url: 'https://blue.example.com/', at: '2026-12-11T10:00:00Z', score: 92, own: null, checks: [check] };
    const api = mockApi({ [`GET ${API}/c1`]: detail({ site: null }), [`POST ${API}/c1/website`]: { status: 422, body: { error: 'Not reached' } } });
    show(owner, '/o/acme?competitor=c1&selectedtab=website');
    expect(await screen.findByText(/was not checked yet/)).toBeInTheDocument();
    await press('Check the website');
    await dismiss('Not reached');
    api.set(`POST ${API}/c1/website`, detail({ site }));
    api.set(`GET ${API}/c1`, detail({ site }));
    await press('Check the website');
    expect(await screen.findByText('Blue Cafe: yes')).toBeInTheDocument();
    expect(screen.getByText(/Check your own website too/)).toBeInTheDocument();
    api.set(`GET ${API}/c1`, detail({ site: { ...site, own: 50, checks: [{ ...check, ok: false, own: true }] } }));
    await press('Check again');
    expect(await screen.findByText('Blue Cafe: no')).toBeInTheDocument();
    expect(screen.getByText('You: yes')).toBeInTheDocument();
    expect(screen.getByText(/Your own website: 50 of 100/)).toBeInTheDocument();
  }, 20_000);

  it('shows how it presents itself, and our own website alone', async () => {
    const analysis = { ...detail().analyses[0]!, profile: { positioning: '', audience: '', prices: '', tone: 'Warm words', offers: '' } };
    const site = { url: 'https://acme.example/', at: '2026-12-11T10:00:00Z', score: 50, own: null, checks: [] };
    mockApi({ [`GET ${API}/me`]: detail({ competitor: us, analyses: [analysis], site }) });
    show(member, '/o/acme?competitor=me&selectedtab=website');
    expect(await screen.findByText('50 of 100')).toBeInTheDocument();
    expect(screen.queryByText(/your own website/i)).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Check again' })).not.toBeInTheDocument();
    await tab(/^AI analysis/);
    expect(await screen.findByText('Warm words')).toBeInTheDocument();
    expect(screen.queryByText('Prices')).not.toBeInTheDocument();
  });

  it('writes figures down', async () => {
    const api = mockApi({
      [`GET ${API}/c1`]: detail(),
      [`POST ${API}/c1/figures`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { followers: 'Give at least one figure', day: 'Pick a day', network: 'Pick it' } } },
    });
    show(member, '/o/acme?competitor=c1');
    await press('Write down figures');
    await press('Save figures');
    expect(await screen.findByText('Give at least one figure')).toBeInTheDocument();
    await choose('Where', 'Google ratings');
    await userEvent.type(screen.getByLabelText('Rating'), '4.5');
    fireEvent.change(screen.getByLabelText('Day'), { target: { value: '2026-12-01' } });
    api.set(`POST ${API}/c1/figures`, detail());
    await press('Save figures');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/c1/figures`).at(-1)!.body).toEqual({ network: 'google', day: '2026-12-01', rating: 4.5 });
    await press('Write down figures');
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  }, 20_000);

  it('starts with Instagram when it has no account', async () => {
    mockApi({ [`GET ${API}/me`]: detail({ competitor: us }) });
    show(member, '/o/acme?competitor=me');
    await press('Write down figures');
    expect(await screen.findByLabelText('Where')).toHaveTextContent('Instagram');
  });

  it('carries the last known count on in the chart', () => {
    const s = series(detail().figures, 'followers');
    expect(s.labels).toEqual(['2026-11-10', '2026-12-01', '2026-12-10']);
    expect(s.series).toEqual([{ key: 'x', label: 'X', data: [100, 100, 120] }, { key: 'instagram', label: 'Instagram', data: [900, 900, 900] }]);
    expect(series(detail().figures, 'rating').series[0]!.label).toBe('Google ratings');
  });
});

describe('suggestions', () => {
  it('move on and become a task', async () => {
    const all = [suggestion(), suggestion({ id: 's2', title: 'Ask for reviews', status: 'planned', task: 't1', assignee: 'sam@acme.com', taskStatus: 'open' }), suggestion({ id: 's3', title: 'Old one', status: 'done', task: 't2', assignee: 'sam@acme.com', taskStatus: null })];
    const api = mockApi({ [`GET ${API}`]: board(), [`GET ${SUGGESTIONS}`]: { status: 500, body: { error: 'Down' } }, 'GET /api/o/acme/staff': { items: [] } });
    show(member, '/o/acme?selectedtab=suggestions');
    expect(await screen.findByText('Down')).toBeInTheDocument();
    api.set(`GET ${SUGGESTIONS}`, { items: all });
    await press('Try again');
    expect(await screen.findByText('Post twice a week')).toBeInTheDocument();
    expect(screen.queryByText('Ask for reviews')).not.toBeInTheDocument();
    await choose('Show', 'All');
    expect(await screen.findByText('Task of sam@acme.com: open')).toBeInTheDocument();
    expect(screen.getByText('Task of sam@acme.com: deleted')).toBeInTheDocument();

    api.set(`PUT ${SUGGESTIONS}/s1`, suggestion({ status: 'in-progress' }));
    await userEvent.click(screen.getAllByLabelText('Where it stands')[0]!);
    await userEvent.click(await screen.findByRole('option', { name: 'In progress' }));
    await dismiss('Suggestion updated.');
    expect(api.to(`PUT ${SUGGESTIONS}/s1`)[0]!.body).toEqual({ status: 'in-progress' });

    await press('Make a task: Post twice a week');
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Make a task: Post twice a week');
    api.set(`PUT ${SUGGESTIONS}/s1`, { status: 422, body: { error: 'Check the highlighted fields.', fields: { dueDate: 'Pick a day', assignee: 'Pick a person' } } });
    await press('Create the task');
    expect(await screen.findByText('Pick a day')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Due'), { target: { value: '2026-12-31' } });
    api.set(`PUT ${SUGGESTIONS}/s1`, suggestion({ task: 't9' }));
    await press('Create the task');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${SUGGESTIONS}/s1`).at(-1)!.body).toEqual({ assignee: 'sam@acme.com', dueDate: '2026-12-31' });
    await press('Make a task: Post twice a week');
    const who = await screen.findByLabelText('Who does it');
    await userEvent.clear(who);
    await press('Create the task');
    expect(await screen.findByText('Pick who does it')).toBeInTheDocument();
  }, 30_000);
});

describe('finding and settings', () => {
  it('searches, adds and dismisses', async () => {
    const api = mockApi({ [`GET ${API}`]: board(), [`GET ${SETUP}`]: setup, [`GET ${FOUND}`]: { status: 500, body: { error: 'Down' } } });
    show(owner, '/o/acme?selectedtab=find');
    expect(await screen.findByText('Down')).toBeInTheDocument();
    api.set(`GET ${FOUND}`, { items: [] });
    await press('Try again');
    expect(await screen.findByText('Nobody is waiting for a decision.')).toBeInTheDocument();
    const found = { id: 'f1', name: 'Green Cafe', website: 'https://green.example.com', place: 'Pune', category: 'Cafe', rating: 4, reviews: null, url: '' };
    api.set(`POST ${FOUND}`, { items: [found], found: 3, added: 2 });
    api.set(`GET ${FOUND}`, { items: [found, { ...found, id: 'f2', name: 'Pink Cafe', rating: null, website: '' }] });
    await userEvent.type(await screen.findByLabelText('What to look for'), ' and bars');
    await userEvent.type(screen.getByLabelText('Where'), ' west');
    await press('Search');
    expect(await screen.findByText('3 businesses found, 2 new.')).toBeInTheDocument();
    expect(api.to(`POST ${FOUND}`)[0]!.body).toEqual({ what: 'cafes and bars', area: 'Pune west' });
    expect(await screen.findByText('Cafe · Pune · 4 stars from 0 ratings')).toBeInTheDocument();
    api.set(`POST ${FOUND}/f1/add`, { items: [] });
    api.set(`POST ${FOUND}/f2/dismiss`, { items: [] });
    await press('Add Green Cafe');
    await dismiss('Added to your competitors.');
    await press('Not a competitor: Pink Cafe');
    await dismiss('It will not come back.');
  }, 20_000);

  it('asks for a search when none is connected', async () => {
    mockApi({ [`GET ${API}`]: board(), [`GET ${SETUP}`]: { ...setup, connected: [] }, [`GET ${FOUND}`]: { items: [] } });
    show(owner, '/o/acme?selectedtab=find');
    expect(await screen.findByText(/Connect a places search/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Search' })).toBeDisabled();
    await tab(/^Settings/);
    expect(await screen.findByText(/No search is connected/)).toBeInTheDocument();
  });

  it('keeps the settings', async () => {
    const api = mockApi({ [`GET ${API}`]: board(), [`GET ${SETUP}`]: { status: 500, body: { error: 'Down' } } });
    show(owner, '/o/acme?selectedtab=settings');
    expect(await screen.findByText('Down')).toBeInTheDocument();
    api.set(`GET ${SETUP}`, setup);
    await press('Try again');
    expect(await screen.findByText('Connected: places search, maps.')).toBeInTheDocument();
    for (const slider of screen.getAllByRole('slider')) fireEvent.change(slider, { target: { value: 0 } });
    await press('Save settings');
    expect(await screen.findByText('At least one part has to count.')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('slider', { name: 'Reach' }), { target: { value: 8 } });
    await userEvent.click(screen.getByLabelText('Refresh competitors by itself'));
    fireEvent.change(screen.getByLabelText('Days between two refreshes'), { target: { value: '40' } });
    expect(await screen.findByText('Enter a whole number from 1 to 30.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Days between two refreshes'), { target: { value: '3' } });
    await userEvent.type(screen.getByLabelText('What you are'), '!');
    await userEvent.type(screen.getByLabelText('Where you are'), '!');
    api.set(`PUT ${SETUP}`, { status: 500, body: { error: 'Not saved' } });
    await press('Save settings');
    expect(await screen.findByText('Not saved')).toBeInTheDocument();
    api.set(`PUT ${SETUP}`, setup);
    await press('Save settings');
    await dismiss('Settings saved.');
    expect(api.to(`PUT ${SETUP}`)[1]!.body).toEqual({ weights: { reach: 8, engagement: 0, activity: 0, growth: 0, reputation: 0, web: 0 }, auto: false, refreshDays: 3, what: 'cafes!', area: 'Pune!' });
  }, 20_000);
});
