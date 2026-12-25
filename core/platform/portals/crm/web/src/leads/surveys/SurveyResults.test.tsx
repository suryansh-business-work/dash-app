import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { custom } from '../../custom.tsx';
import { CRM, definition, member, owner, pick } from '../../fixtures.ts';
import type { Survey, SurveyShare } from '../detail/tabsApi.ts';
import { answerText, timeText, type SurveyDashboard, type SurveyNumbers, type SurveyResponse, type Totals } from './openApi.ts';
import { withSource } from './SurveySharing.tsx';

vi.mock('react-chartjs-2', () => {
  const stub = (kind: string) => () => <canvas data-kind={kind} />;
  return { Bar: stub('bar'), Line: stub('line'), Doughnut: stub('doughnut'), PolarArea: stub('polar') };
});
vi.setConfig({ testTimeout: 30_000 });

const totals = (over: Partial<Totals> = {}): Totals => ({ views: 10, starts: 8, sent: 6, completions: 5, verified: 5, waiting: 1, startRate: 0.8, completionRate: 0.625, averageSeconds: 125, ...over });
const share = (over: Partial<SurveyShare> = {}): SurveyShare => ({ state: 'live', mode: 'verified', thanks: 'Bye', url: 'https://crm.test/s/tok', sharedAt: null, closedAt: null, ...over });
const question = (qid: string, type: 'SECTION' | 'TEXT' | 'MCQ', label: string) => ({ qid, type, label, help: '', required: false, multi: type === 'MCQ', options: [] });
const survey = (over: Partial<Survey> = {}): Survey => ({
  id: 's1', title: 'After the visit', description: 'Guests', category: '', subCategory: '', active: true, sections: [], createdAt: null, updatedAt: null, share: share(),
  questions: [question('s', 'SECTION', 'You'), question('q1', 'TEXT', 'Your name'), question('q2', 'MCQ', 'Days')], ...over,
});
const numbers = {
  range: 'month', generatedAt: '2026-12-19T10:00:00Z', partial: true, most: 50_000, totals: totals(),
  sources: [{ key: 'news', views: 6, completions: 4 }, { key: '', views: 4, completions: 1 }], devices: [{ key: 'phone', views: 9, completions: 5 }, { key: '', views: 1, completions: 0 }],
  trend: { bucket: 'DAY' as const, points: [{ period: '2026-12-18', views: 10, starts: 8, completions: 5 }] },
};
const dashboard: SurveyDashboard = {
  ...numbers, states: { live: 1, closed: 0, none: 1 },
  surveys: [{ id: 's1', title: 'After the visit', state: 'live', mode: 'verified', totals: totals() }, { id: 's2', title: 'Old', state: 'none', mode: 'anonymous', totals: totals({ averageSeconds: null }) }],
};
const q = { multi: false, answered: 5, skipped: 1, options: [], average: null, nps: null, texts: [] };
const insights: SurveyNumbers = {
  ...numbers, survey: survey(), stopped: [{ qid: 'q1', label: 'Your name', count: 2 }],
  questions: [
    { ...q, qid: 'q1', type: 'TEXT', label: 'Your name', texts: ['Asha'] },
    { ...q, qid: 'q2', type: 'MCQ', label: 'Days', multi: true, options: [{ label: 'Sat', count: 4, share: 0.8 }, { label: 'Sun', count: 1, share: 0.2 }] },
    { ...q, qid: 'q3', type: 'RATING', label: 'The room', average: 4.25 },
    { ...q, qid: 'q5', type: 'RATING', label: 'The food', scale: 10, average: 7 },
    { ...q, qid: 'q6', type: 'NUMBER', label: 'People', average: 12 },
    { ...q, qid: 'q4', type: 'NPS', label: 'Recommend us?', average: 8, nps: { score: 40, promoters: 3, passives: 1, detractors: 1 } },
    { ...q, qid: 'q5', type: 'TEXT', label: 'Anything else', answered: 0, skipped: 6 },
  ],
};
const response = (over: Partial<SurveyResponse> = {}): SurveyResponse => ({
  id: 'r1', state: 'done', source: 'news', device: 'phone', email: 'asha@blue.in', verified: true, lead: 'l1', leadName: 'Blue Cafe', answers: { q1: 'Asha', q2: ['Sat', 'Sun'] },
  startedAt: '2026-12-18T10:00:00Z', submittedAt: '2026-12-18T10:01:00Z', seconds: 60, stoppedAfter: null, ...over,
});

const Page = custom['survey-results']!;
const BASE = '/o/acme/survey-results';
const at = (path = '', session = owner) => renderPage(<Page title="Survey results" />, { session, definition, path: `${BASE}${path}` });
const onlyHeading = (name: string) => expect(screen.getAllByRole('heading', { level: 1 }).map((h) => h.textContent)).toEqual([name]);
const LIST = `GET ${CRM}/surveys`;
const down = { status: 500, body: { error: 'Down' } };

describe('words', () => {
  it('writes times, answers and links', () => {
    expect([timeText(null), timeText(9.4), timeText(125)]).toEqual(['—', '9 s', '2 min 5 s']);
    expect([answerText(undefined), answerText('a'), answerText(['a', 'b'])]).toEqual(['', 'a', 'a, b']);
    expect(withSource('https://x/s/t', ' my news ')).toBe('https://x/s/t?source=my%20news');
  });
});

describe('the survey dashboard', () => {
  it('shows every survey in numbers for a period', async () => {
    const api = mockApi({ [`GET ${CRM}/survey-dashboard`]: dashboard });
    const last = () => api.to(`GET ${CRM}/survey-dashboard`).at(-1)!.query;
    at();
    expect(await screen.findByText('1 live · 0 closed · 1 not shared')).toBeInTheDocument();
    onlyHeading('Survey results');
    expect(screen.getByText('63% of who started')).toBeInTheDocument();
    expect(screen.getByText('1 still wait for their code')).toBeInTheDocument();
    expect(screen.getByText(/Only the newest 50,000 visits/)).toBeInTheDocument();
    const table = screen.getByRole('table', { name: 'Surveys' });
    expect(within(table).getByRole('link', { name: 'After the visit' })).toHaveAttribute('href', `${BASE}/s1`);
    expect(last().get('range')).toBe('month');
    await userEvent.click(screen.getByRole('button', { name: 'All time' }));
    await waitFor(() => expect(last().get('range')).toBe('all'));
    await userEvent.click(screen.getByRole('button', { name: 'Custom' }));
    expect(await screen.findByText('Pick a From and To day for a custom range.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-12-01' } });
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '2026-12-10' } });
    await waitFor(() => expect(Object.fromEntries(last())).toMatchObject({ range: 'custom', from: '2026-12-01', to: '2026-12-10' }));
    await userEvent.click(screen.getByRole('button', { name: 'This month' }));
    await waitFor(() => expect(last().get('range')).toBe('month'));
  });

  it('leaves the proven addresses out when no survey asks for them', async () => {
    mockApi({ [`GET ${CRM}/survey-dashboard`]: { ...dashboard, partial: false, surveys: dashboard.surveys.slice(1) } });
    at();
    expect(await screen.findByText('Average time', { selector: 'div' })).toBeInTheDocument();
    expect(screen.queryByText('Proven addresses')).not.toBeInTheDocument();
  });

  it('has an empty and an error state', async () => {
    const api = mockApi({ [`GET ${CRM}/survey-dashboard`]: { ...dashboard, surveys: [] } });
    const { unmount } = at();
    expect(await screen.findByRole('link', { name: 'Create one' })).toHaveAttribute('href', '/o/acme/lead-surveys');
    unmount();
    api.set(`GET ${CRM}/survey-dashboard`, down);
    at();
    expect(await screen.findByText('Down')).toBeInTheDocument();
  });

  it('answers an unknown address and an unknown survey with not found', async () => {
    const api = mockApi({ [LIST]: { surveys: [] } });
    for (const path of ['/s1/more', '/gone']) {
      const { unmount } = at(path);
      expect(await screen.findByRole('heading', { name: 'Page not found' })).toBeInTheDocument();
      unmount();
    }
    api.set(LIST, down);
    at('/s1');
    expect(await screen.findByText('Down')).toBeInTheDocument();
  });
});

describe('the insights of a survey', () => {
  const path = `GET ${CRM}/surveys/s1/insights`;

  it('shows the funnel, where people stop and every question', async () => {
    mockApi({ [LIST]: { surveys: [survey()] }, [path]: insights });
    at('/s1');
    expect(await screen.findByRole('heading', { name: 'Recommend us?' })).toBeInTheDocument();
    onlyHeading('After the visit');
    expect(screen.getByText('Proven addresses')).toBeInTheDocument();
    expect(screen.getByText('From 1 to 5')).toBeInTheDocument();
    expect(screen.getByText('From 1 to 10')).toBeInTheDocument();
    expect(screen.getByText('Of the numbers given')).toBeInTheDocument();
    expect(screen.getByText('1 undecided, 1 would not')).toBeInTheDocument();
    expect(screen.getByText(/Several answers could be picked/)).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Newest answers to Your name' })).toHaveTextContent('Asha');
    expect(screen.getByText('0 answered, 6 skipped')).toBeInTheDocument();
  });

  it('says when nobody came, when nobody stopped, and when it fails', async () => {
    const api = mockApi({ [LIST]: { surveys: [survey({ share: undefined })] }, [path]: { ...insights, totals: totals({ views: 0 }) } });
    const { unmount } = at('/s1');
    expect(await screen.findByText(/Nobody opened this survey in this period/)).toBeInTheDocument();
    expect(screen.getByText('Not shared')).toBeInTheDocument();
    unmount();
    api.set(path, { ...insights, stopped: [] });
    const second = at('/s1');
    expect(await screen.findByText('Everybody who started went on to the end.')).toBeInTheDocument();
    second.unmount();
    api.set(path, down);
    at('/s1');
    expect(await screen.findByText('Down')).toBeInTheDocument();
  });
});

describe('the responses of a survey', () => {
  const path = '/s1?selectedtab=responses';
  const GET = `GET ${CRM}/surveys/s1/responses`;
  const DELETE = `DELETE ${CRM}/survey-responses/r1`;
  const list = (items: SurveyResponse[], total = items.length) => ({ items, total, page: 1, pageSize: 25 });
  const gone = (name?: string) => waitFor(() => expect(screen.queryByRole('dialog', { name })).not.toBeInTheDocument());
  const openOne = async (name: string) => {
    await userEvent.click(await screen.findByRole('button', { name: `Open the response of ${name}` }));
    return screen.findByRole('dialog', { name });
  };

  it('lists and opens responses', async () => {
    const nameless = response({ id: 'r2', state: 'started', email: null, verified: false, lead: null, leadName: null, source: '', device: '', answers: {}, startedAt: null, submittedAt: null, seconds: null, stoppedAfter: 'Your name' });
    mockApi({ [LIST]: { surveys: [survey()] }, [GET]: list([response(), nameless, response({ id: 'r3', state: 'waiting', verified: false, email: 'x@y.co', leadName: '' })]) });
    at(path);
    let dialog = await openOne('asha@blue.in');
    expect(within(dialog).getByText('Sat, Sun')).toBeInTheDocument();
    expect(within(dialog).getByRole('link', { name: 'Blue Cafe' })).toHaveAttribute('href', '/o/acme/leads/l1');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await gone();
    onlyHeading('After the visit');
    dialog = await openOne('No name');
    expect(within(dialog).getAllByText('No answer')).toHaveLength(2);
    expect(within(dialog).getByText('Stopped after:')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await gone();
    dialog = await openOne('x@y.co (not proven)');
    expect(within(dialog).getByRole('link', { name: 'The lead' })).toBeInTheDocument();
  });

  it('filters, turns the page and deletes one with care', async () => {
    const api = mockApi({ [LIST]: { surveys: [survey()] }, [GET]: list([response()], 60), [DELETE]: { status: 500, body: { error: 'Not now' } } });
    const last = () => Object.fromEntries(api.to(GET).at(-1)!.query);
    at(path);
    await userEvent.click(await screen.findByRole('button', { name: /next page/i }));
    await waitFor(() => expect(last().page).toBe('2'));
    await pick('State', 'Not finished');
    await userEvent.type(screen.getByLabelText('Search email addresses'), 'blue');
    await waitFor(() => expect(last()).toEqual({ state: 'started', email: 'blue', page: '1' }));

    const dialog = await openOne('asha@blue.in');
    const erase = async (button: string) => {
      await userEvent.click(within(dialog).getByText('Delete'));
      const question = await screen.findByRole('dialog', { name: 'Delete this response?' });
      await userEvent.click(within(question).getByRole('button', { name: button }));
      await gone('Delete this response?');
    };
    await erase('Cancel');
    expect(api.to(DELETE)).toHaveLength(0);
    await erase('Delete');
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    api.set(DELETE, { ok: true });
    await erase('Delete');
    expect(await screen.findByText('Response deleted.')).toBeInTheDocument();
    await gone();
  });

  it('has an empty, a no-match and an error state, and members cannot delete', async () => {
    const api = mockApi({ [LIST]: { surveys: [survey()] }, [GET]: list([]) });
    const { unmount } = at(path, member);
    expect(await screen.findByText(/No responses yet/)).toBeInTheDocument();
    await pick('State', 'Sent');
    expect(await screen.findByText(/No response fits/)).toBeInTheDocument();
    unmount();
    api.set(GET, down);
    const second = at(path, member);
    expect(await screen.findByText('Down')).toBeInTheDocument();
    second.unmount();
    api.set(GET, list([response()]));
    at(path, member);
    const dialog = await openOne('asha@blue.in');
    expect(within(dialog).queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
  });
});

describe('sharing a survey', () => {
  const path = '/s1?selectedtab=share';
  const PUT = `PUT ${CRM}/surveys/s1/share`;
  const DELETE = `DELETE ${CRM}/surveys/s1/share`;
  const clipboard = (writeText: () => Promise<void>) => {
    const write = vi.fn(writeText);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: write }, configurable: true });
    return write;
  };

  it('shares a survey that was not shared yet', async () => {
    const api = mockApi({ [LIST]: { surveys: [survey({ share: undefined })] }, [PUT]: survey() });
    at(path);
    expect(await screen.findByText(/This survey is not shared yet/)).toBeInTheDocument();
    onlyHeading('After the visit');
    await userEvent.click(screen.getByRole('radio', { name: /With an email address/ }));
    await userEvent.type(screen.getByLabelText('Thank-you text (optional)'), 'Bye');
    api.set(LIST, { surveys: [survey()] });
    await userEvent.click(screen.getByRole('button', { name: 'Share the survey' }));
    expect(await screen.findByLabelText('Link')).toHaveValue('https://crm.test/s/tok');
    expect(api.to(PUT)[0]!.body).toEqual({ mode: 'verified', thanks: 'Bye', closesOn: '', maxAnswers: null });
  });

  it('copies the link with its source and saves', async () => {
    mockApi({ [LIST]: { surveys: [survey()] }, [PUT]: survey() });
    at(path);
    const source = await screen.findByLabelText('Where you post it (optional)');
    await userEvent.type(source, 'counter');
    const write = clipboard(() => Promise.resolve());
    fireEvent.focus(screen.getByLabelText('Link'));
    await userEvent.click(screen.getByRole('button', { name: 'Copy link' }));
    expect(await screen.findByText('Link copied.')).toBeInTheDocument();
    expect(write).toHaveBeenCalledWith('https://crm.test/s/tok?source=counter');
    clipboard(() => Promise.reject(new Error('denied')));
    await userEvent.click(screen.getByRole('button', { name: 'Copy link' }));
    expect(await screen.findByText('Select the link and copy it by hand.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
  });

  it('stops the link with care', async () => {
    const api = mockApi({ [LIST]: { surveys: [survey()] }, [DELETE]: { status: 500, body: { error: 'Not now' } } });
    at(path);
    const answer = async (button: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Stop the link' }));
      const dialog = await screen.findByRole('dialog', { name: 'Stop the link?' });
      await userEvent.click(within(dialog).getByRole('button', { name: button }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await answer('Cancel');
    expect(api.to(DELETE)).toHaveLength(0);
    await answer('Stop the link');
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    api.set(DELETE, survey());
    api.set(LIST, { surveys: [survey({ active: false, share: share({ state: 'closed', url: null }) })] });
    await answer('Stop the link');
    expect(await screen.findByText(/The link was stopped\. A shared/)).toBeInTheDocument();
    expect(screen.getByText(/This survey is off/)).toBeInTheDocument();
  });

  it('lets members copy, not change', async () => {
    mockApi({ [LIST]: { surveys: [survey()] } });
    at(path, member);
    expect(await screen.findByText(/Only owners and admins can share/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Copy link' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Stop the link' })).not.toBeInTheDocument();
  });
});
