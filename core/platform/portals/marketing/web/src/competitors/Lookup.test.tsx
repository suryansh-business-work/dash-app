import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { definition, member, owner } from '../fixtures.ts';
import { choose } from '../planner/fixtures.ts';
import type { Looked } from './api.ts';
import { Competitors } from './Competitors.tsx';
import { board } from './fixtures.ts';

vi.mock('react-chartjs-2', () => ({ Line: () => <div />, Bar: () => <div />, Doughnut: () => <div /> }));

const API = '/api/o/acme/competitors';
const LOOK = 'POST /api/o/acme/profiles/lookup';
const show = (session = owner) => renderPage(<Competitors title="Competitors" />, { definition, session, path: '/o/acme' });
const press = async (name: string | RegExp) => userEvent.click(await screen.findByRole('button', { name }));
const found = (more: Partial<Looked> = {}): Looked => ({
  network: 'instagram', username: 'bluecafe', status: 'found', fetchedAt: '2026-12-10T10:00:00Z', fromCache: false, note: 'Read from public web pages.',
  profile: { name: 'Blue Cafe', bio: 'Coffee and cake', website: 'https://blue.example.com', followers: '12K', topics: ['coffee'] },
  findings: [{ signal: 'Posting', summary: 'Posts every day.', sourceUrls: ['https://news.example.com/blue'] }],
  sources: [{ title: 'Blue Cafe on Instagram', url: 'https://instagram.com/bluecafe', network: true }, { title: '', url: 'https://news.example.com/blue', network: false }],
  ...more,
});

describe('looking up a public profile', () => {
  it('is for managers only', async () => {
    mockApi({ [`GET ${API}`]: board() });
    show(member);
    await screen.findByText('Your score');
    expect(screen.queryByRole('button', { name: 'Look up a public profile' })).not.toBeInTheDocument();
  });

  it('asks for what is missing, shows what the pages say and where each part was read', async () => {
    const api = mockApi({ [`GET ${API}`]: board(), [LOOK]: found() });
    show();
    await press('Look up a public profile');
    const box = await screen.findByRole('dialog', { name: 'Look up a public profile' });
    await userEvent.click(within(box).getByRole('button', { name: 'Look up' }));
    expect(await within(box).findByText('Give a handle, or the address of a profile')).toBeInTheDocument();

    await choose('Network', 'Instagram', box);
    await userEvent.type(within(box).getByLabelText('Handle or link'), '@bluecafe');
    await userEvent.type(within(box).getByLabelText('City or area'), 'Pune');
    await userEvent.click(within(box).getByRole('button', { name: 'Look up' }));
    const result = await within(box).findByRole('region', { name: 'What was found' });
    expect(api.to(LOOK)[0]!.body).toEqual({ network: 'instagram', username: '@bluecafe', place: 'Pune', refresh: false });
    expect(within(result).getByRole('heading', { name: 'Blue Cafe' })).toBeInTheDocument();
    expect(within(result).getByText('12K followers · https://blue.example.com')).toBeInTheDocument();
    expect(within(result).getByText('coffee')).toBeInTheDocument();
    expect(within(result).getByText('Posts every day.')).toBeInTheDocument();
    expect(within(result).getAllByRole('link', { name: 'https://news.example.com/blue' })).toHaveLength(2);
    expect(within(result).getByRole('link', { name: 'Blue Cafe on Instagram' })).toHaveAttribute('href', 'https://instagram.com/bluecafe');
    expect(within(result).getByText(/Looked up now/)).toBeInTheDocument();
  });

  it('says when an earlier lookup is shown and asks again on request', async () => {
    const api = mockApi({ [`GET ${API}`]: board(), [LOOK]: found({ fromCache: true, profile: { name: '', bio: '', website: '', followers: '', topics: [] }, findings: [] }) });
    show();
    await press('Look up a public profile');
    const box = await screen.findByRole('dialog', { name: 'Look up a public profile' });
    await userEvent.type(within(box).getByLabelText('Handle or link'), 'bluecafe');
    await userEvent.click(within(box).getByRole('checkbox', { name: /Search again/ }));
    await userEvent.click(within(box).getByRole('button', { name: 'Look up' }));
    expect(await within(box).findByRole('heading', { name: '@bluecafe' })).toBeInTheDocument();
    expect(within(box).getByText(/Looked up earlier/)).toBeInTheDocument();
    expect(api.to(LOOK)[0]!.body).toMatchObject({ refresh: true });
  });

  it('says so when nothing was found, or when no web search is connected', async () => {
    const api = mockApi({ [`GET ${API}`]: board(), [LOOK]: found({ status: 'not-found', message: 'No public page about this profile was found.' }) });
    show();
    await press('Look up a public profile');
    const box = await screen.findByRole('dialog', { name: 'Look up a public profile' });
    await userEvent.type(within(box).getByLabelText('Handle or link'), 'nobody');
    await userEvent.click(within(box).getByRole('button', { name: 'Look up' }));
    expect(await within(box).findByText('No public page about this profile was found.')).toBeInTheDocument();
    api.set(LOOK, { status: 409, body: { error: 'Connect a web search in the Integrations portal first.' } });
    await userEvent.click(within(box).getByRole('button', { name: 'Look up' }));
    expect(await within(box).findByText('Connect a web search in the Integrations portal first.')).toBeInTheDocument();
    await userEvent.click(within(box).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
