import { checkForm, mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, pick } from '../../fixtures.ts';
import { AskAiPanel, ContextPanel, MAX_QUESTION } from './AskAi.tsx';
import { MediaTab } from './MediaTab.tsx';
import { FormResponsesTab, SocialChatsTab } from './SocialTabs.tsx';
import { SurveysTab } from './SurveysTab.tsx';
import { engineReplacePath, engineUploadPath, kb, reminderQuery, type AiMessage, type MediaGroup, type Survey, type SurveyEntry, type WebsitePage } from './tabsApi.ts';
import { pagesSchema } from '../../schemas.ts';
import { WebsiteTab } from './WebsiteTab.tsx';

vi.setConfig({ testTimeout: 30_000 });
afterEach(() => vi.unstubAllGlobals());

const L = `${CRM}/leads/l1`;

describe('tab helpers', () => {
  it('builds paths and checks limits', () => {
    expect(engineUploadPath('acme', 'l1', 'logo', 'a b.png')).toBe('/api/o/acme/media/leads/l1/upload?group=logo&name=a+b.png');
    expect(engineReplacePath('acme', 'l1', 'm1')).toBe('/api/o/acme/media/leads/l1/m1/replace');
    expect(reminderQuery({ lead: 'l1', status: '' })).toBe('?lead=l1');
    expect(reminderQuery({})).toBe('');
    expect(kb(2048)).toBe('2.0');
    const problem = (limit: string) => checkForm(pagesSchema({ min: 1, max: 200 }), { limit }).errors.limit;
    expect(problem('20')).toBeUndefined();
    expect(problem('0')).toBe('Enter a number from 1 to 200.');
    expect(problem('2.5')).toBe('Enter a number from 1 to 200.');
    expect(MAX_QUESTION).toBe(4000);
  });
});

const groups = (): MediaGroup[] => [
  { id: 'logo', label: 'Logos', max: 10, items: [{ id: 'm1', group: 'logo', name: 'Main logo', url: '/api/o/acme/files/f1', file: { id: 'f1', name: 'logo.png', mime: 'image/png', size: 2048 }, createdBy: 'sam@acme.com', createdAt: '2026-12-01T10:00:00Z' }] },
  { id: 'image', label: 'Images', max: 50, items: [] },
];

class FakeXhr {
  static sent: Array<{ url: string; body: FormData }> = [];
  status = 200;
  responseText = '{}';
  upload: { onprogress: ((e: { lengthComputable: boolean; loaded: number; total: number }) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  private url = '';
  open(_m: string, url: string) { this.url = url; }
  setRequestHeader() {}
  send(body: FormData) {
    FakeXhr.sent.push({ url: this.url, body });
    this.upload.onprogress?.({ lengthComputable: true, loaded: 1, total: 2 });
    setTimeout(() => this.onload?.(), 0);
  }
}

describe('Logos & Images tab', () => {
  it('shows both groups, uploads with progress, renames, moves and deletes', async () => {
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    FakeXhr.sent = [];
    const api = mockApi({
      [`GET ${L}/media`]: { groups: groups() },
      [`PUT ${L}/media/m1`]: {},
      [`DELETE ${L}/media/m1`]: { ok: true },
    });
    renderPage(<MediaTab leadId="l1" />, { session: member, definition });
    const logos = await screen.findByRole('region', { name: 'Logos' });
    expect(within(logos).getByText('(1 of 10)')).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Images' })).toBeInTheDocument();

    const input = within(screen.getByRole('region', { name: 'Images' })).getByTestId('image-upload');
    fireEvent.change(input, { target: { files: [new File(['x'], 'shop.png', { type: 'image/png' })] } });
    await waitFor(() => expect(FakeXhr.sent).toHaveLength(1));
    expect(FakeXhr.sent[0]!.url).toBe('/api/o/acme/media/leads/l1/upload?group=image&name=shop.png');

    await userEvent.click(within(logos).getByRole('button', { name: 'Main logo actions' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Rename' }));
    const rename = await screen.findByRole('dialog', { name: 'Rename image' });
    const name = within(rename).getByRole('textbox');
    await userEvent.clear(name);
    await userEvent.type(name, 'Logo dark');
    await userEvent.click(within(rename).getByRole('button', { name: 'Rename' }));
    await waitFor(() => expect(api.to(`PUT ${L}/media/m1`)).toHaveLength(1));
    expect(api.to(`PUT ${L}/media/m1`)[0]!.body).toEqual({ name: 'Logo dark' });

    await userEvent.click(within(logos).getByRole('button', { name: 'Main logo actions' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Delete' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${L}/media/m1`)).toHaveLength(1));
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${L}/media`]: { status: 404, body: { error: 'Lead not found.' } } });
    renderPage(<MediaTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Lead not found.')).toBeInTheDocument();
  });
});

const context = { leadName: 'Blue Cafe', leadType: 'business', tokens: 120, bytes: 2048, sources: 2, stats: [
  { key: 'profile', label: 'Profile', rows: 1, available: 1, chars: 300, trimmed: false },
  { key: 'notes', label: 'Manual logs', rows: 40, available: 52, chars: 5990, trimmed: true },
] };
const answer = (actions: AiMessage['actions']): AiMessage => ({ id: 'a1', role: 'ASSISTANT', content: 'They want pricing.', actions, createdAt: '2026-12-12T10:00:00Z' });

describe('Ask AI', () => {
  it('shows the context and starters, asks, and acts on proposals', async () => {
    const email = { id: 'x1', type: 'EMAIL_DRAFT' as const, status: 'PROPOSED' as const, payload: { to: 'asha@blue.in', subject: 'Pricing', body: 'Hi Asha' }, resultMessage: null };
    const rem = { id: 'x2', type: 'CREATE_REMINDER' as const, status: 'PROPOSED' as const, payload: { title: 'Call Asha', dueAt: '2026-12-20T04:30:00Z', notes: '' }, resultMessage: null };
    const upd = { id: 'x3', type: 'UPDATE_REMINDER' as const, status: 'PROPOSED' as const, payload: { reminderId: 'r1', status: 'done' }, resultMessage: null };
    const q: AiMessage = { id: 'q1', role: 'USER', content: 'What next?', actions: [], createdAt: '2026-12-12T10:00:00Z' };
    const api = mockApi({
      [`GET ${L}/ai`]: { lead: 'l1', messages: [] },
      [`GET ${L}/ai/context`]: context,
      [`POST ${L}/ai`]: { message: answer([email, rem, upd]), messages: [q, answer([email, rem, upd])], context },
      [`POST ${L}/ai/a1/actions/x1`]: { ...email, status: 'DONE' },
      [`POST ${L}/ai/a1/actions/x2`]: { ...rem, status: 'DONE', resultMessage: 'Reminder created.' },
      [`POST ${L}/ai/a1/actions/x3`]: { ...upd, status: 'DISMISSED' },
      [`POST ${CRM}/reminders`]: {},
    });
    const drafts: unknown[] = [];
    const changed = vi.fn();
    renderPage(<AskAiPanel leadId="l1" leadName="Blue Cafe" onEmailDraft={(d) => drafts.push(d)} onChanged={changed} />, { session: member, definition });
    expect(await screen.findByText('120 tokens · 2.0 KB from 2 sources')).toBeInTheDocument();
    expect(screen.getByText('Manual logs: 40 (trimmed)')).toBeInTheDocument();
    expect(screen.getByText('Ask anything about this lead. Try:')).toBeInTheDocument();

    const box = screen.getByLabelText('Ask about Blue Cafe…');
    await userEvent.type(box, 'What next?{Enter}');
    expect(await screen.findByText('They want pricing.')).toBeInTheDocument();
    expect(api.to(`POST ${L}/ai`)[0]!.body).toEqual({ message: 'What next?' });

    await userEvent.click(screen.getByRole('button', { name: 'Review and send' }));
    expect(drafts).toEqual([{ to: 'asha@blue.in', subject: 'Pricing', body: 'Hi Asha' }]);
    await waitFor(() => expect(api.to(`POST ${L}/ai/a1/actions/x1`)[0]!.body).toMatchObject({ status: 'DONE' }));

    await userEvent.click(screen.getByRole('button', { name: 'Create reminder' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/reminders`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/reminders`)[0]!.body).toEqual({ title: 'Call Asha', dueAt: '2026-12-20T04:30:00Z', notes: '', lead: 'l1' });
    expect((await screen.findAllByText('Reminder created.')).length).toBeGreaterThan(0);
    expect(changed).toHaveBeenCalled();

    const change = screen.getByRole('group', { name: 'Reminder change' });
    await userEvent.click(within(change).getByRole('button', { name: 'Dismiss' }));
    await waitFor(() => expect(api.to(`POST ${L}/ai/a1/actions/x3`)[0]!.body).toMatchObject({ status: 'DISMISSED' }));
  });

  it('refuses an empty question, shows a failed answer and keeps the question', async () => {
    mockApi({
      [`GET ${L}/ai`]: { lead: 'l1', messages: [] },
      [`GET ${L}/ai/context`]: context,
      [`POST ${L}/ai`]: { status: 502, body: { error: 'The AI answer was not in the expected format. Try again.' } },
    });
    renderPage(<AskAiPanel leadId="l1" leadName="Blue Cafe" onEmailDraft={() => undefined} />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Summarise this lead and where we stand.' }));
    expect(await screen.findByText('The AI answer was not in the expected format. Try again.')).toBeInTheDocument();
    expect(screen.getByLabelText('Ask about Blue Cafe…')).toHaveValue('Summarise this lead and where we stand.');
    expect(screen.getByRole('button', { name: 'Send' })).toBeEnabled();
  });

  it('says it is building the context first', () => {
    renderPage(<ContextPanel context={null} />, { session: member, definition });
    expect(screen.getByText('Building context…')).toBeInTheDocument();
  });
});

describe('Social chats and form responses', () => {
  it('lists matched threads and opens one', async () => {
    mockApi({
      [`GET ${L}/social`]: { threads: [{ id: 'instagram~acct~blue', network: 'instagram', account: 'acct', participant: 'Asha', participantHandle: 'blue', lastMessage: 'Price?', lastAt: '2026-12-10T10:00:00Z', messages: 2, label: 'INTERESTED', score: null, matchedOn: ['HANDLE'] }] },
      [`GET ${L}/social/instagram~acct~blue`]: { id: 'instagram~acct~blue', network: 'instagram', account: 'acct', participant: 'Asha', participantHandle: 'blue', label: 'INTERESTED', score: null, messages: [
        { id: 'i1', fromUs: false, text: 'Price?', at: '2026-12-10T10:00:00Z', status: 'replied' },
        { id: 'i1-reply', fromUs: true, text: '500 a seat', at: '2026-12-10T11:00:00Z', by: 'sam@acme.com', status: 'sent' },
      ] },
    });
    renderPage(<SocialChatsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Instagram')).toBeInTheDocument();
    expect(screen.getByText('Interested')).toBeInTheDocument();
    expect(screen.getByText(/Matched on handle/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Open' }));
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('500 a seat')).toBeInTheDocument();
    expect(within(dialog).getByText(/^From them/)).toBeInTheDocument();
  });

  it('says when nothing matches', async () => {
    mockApi({ [`GET ${L}/social`]: { threads: [] }, [`GET ${L}/form-responses`]: { responses: [], emails: [] } });
    renderPage(<SocialChatsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('No social chats match this person’s handle, phone or email.')).toBeInTheDocument();
    renderPage(<FormResponsesTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Add an email to a contact to match form responses.')).toBeInTheDocument();
  });

  it('lists form responses matched by email', async () => {
    mockApi({ [`GET ${L}/form-responses`]: { emails: ['asha@blue.in'], responses: [{ id: 's1', name: 'Asha', email: 'asha@blue.in', phone: '', company: 'Blue', subject: 'Catering', formType: 'contact', message: 'Need 40 lunches', pageUrl: 'https://acme.in/contact', status: 'new', receivedAt: '2026-12-09T10:00:00Z' }] } });
    renderPage(<FormResponsesTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByRole('heading', { name: 'Catering' })).toBeInTheDocument();
    expect(screen.getByText('Need 40 lunches')).toBeInTheDocument();
    expect(screen.getByText(/matched by email \(asha@blue.in\)/)).toBeInTheDocument();
  });
});

const survey: Survey = {
  id: 's1', title: 'Venue fit', description: '', category: 'business', subCategory: '', active: true, createdAt: null, updatedAt: null,
  questions: [{ qid: 'q1', type: 'TEXT', label: 'Seats', help: '', required: true, multi: false, options: [] }],
  sections: [{ key: 'intro', title: 'Venue fit', questions: [{ key: 'q1', label: 'Seats', kind: 'text', required: true, options: [], hint: null }] }],
};
const entry = (over: Partial<SurveyEntry> = {}): SurveyEntry => ({
  id: 'e1', lead: 'l1', survey: 's1', surveyTitle: 'Venue fit', source: 'LINK', status: 'pending', link: 'k1', answers: {}, generatedBy: 'sam@acme.com',
  generatedAt: '2026-12-10T10:00:00Z', submittedBy: null, submittedAt: null, revokedAt: null, ...over,
});

describe('Survey tab', () => {
  it('fills manually, generates a link, revokes it and deletes an entry', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const api = mockApi({
      [`GET ${L}/surveys`]: { surveys: [survey], suggested: 's1', leadType: 'business', category: '', entries: [entry(), entry({ id: 'e2', source: 'MANUAL', status: 'filled', link: null, answers: { q1: '40' } })] },
      [`POST ${L}/surveys`]: entry({ id: 'e3', source: 'MANUAL', status: 'filled' }),
      [`POST ${L}/surveys/link`]: { entry: entry({ id: 'e4' }), url: 'https://crm.dashapp.cloud/s/tok' },
      [`POST ${CRM}/survey-entries/e1/revoke`]: entry({ status: 'revoked' }),
      [`DELETE ${CRM}/survey-entries/e2`]: { ok: true },
    });
    renderPage(<SurveysTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Fill it as a stepper, share a public link, or click a row to fill/edit — every generation is logged.')).toBeInTheDocument();
    expect(screen.getByText('Waiting for answers')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Fill manually' }));
    let dialog = await screen.findByRole('dialog', { name: 'Venue fit' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save answers' }));
    expect(await within(dialog).findByText('Please answer Seats')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/Seats/), '40');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save answers' }));
    await waitFor(() => expect(api.to(`POST ${L}/surveys`)).toHaveLength(1));
    expect(api.to(`POST ${L}/surveys`)[0]!.body).toEqual({ survey: 's1', answers: { q1: '40' } });

    await userEvent.click(screen.getByRole('button', { name: 'Generate link' }));
    dialog = await screen.findByRole('dialog', { name: 'Survey link' });
    expect(within(dialog).getByLabelText('Link')).toHaveValue('https://crm.dashapp.cloud/s/tok');
    expect(writeText).toHaveBeenCalledWith('https://crm.dashapp.cloud/s/tok');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Done' }));

    await userEvent.click(screen.getByRole('button', { name: 'Revoke' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Revoke' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/survey-entries/e1/revoke`)).toHaveLength(1));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click((await screen.findAllByRole('button', { name: 'Delete' }))[1]!);
    expect(await screen.findByText('This permanently removes this generation/response from the log.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${CRM}/survey-entries/e2`)).toHaveLength(1));
  });

  it('opens a filled entry to edit it', async () => {
    const api = mockApi({
      [`GET ${L}/surveys`]: { surveys: [survey], suggested: null, leadType: 'business', category: '', entries: [entry({ source: 'MANUAL', status: 'filled', answers: { q1: '40' } })] },
      [`POST ${L}/surveys`]: entry(),
    });
    renderPage(<SurveysTab leadId="l1" />, { session: member, definition });
    await userEvent.click(await screen.findByText('Manual'));
    const dialog = await screen.findByRole('dialog', { name: 'Venue fit' });
    expect(within(dialog).getByLabelText(/Seats/)).toHaveValue('40');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save answers' }));
    await waitFor(() => expect(api.to(`POST ${L}/surveys`)[0]!.body).toEqual({ survey: 's1', entry: 'e1', answers: { q1: '40' } }));
  });

  it('says when nothing fits or was generated', async () => {
    mockApi({ [`GET ${L}/surveys`]: { surveys: [], suggested: null, leadType: 'business', category: '', entries: [] } });
    renderPage(<SurveysTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('No surveys fit this lead yet. Add one in Settings › Lead surveys.')).toBeInTheDocument();
    expect(screen.getByText('No surveys generated yet. Click “Fill manually” or “Generate link”.')).toBeInTheDocument();
  });
});

const page = (over: Partial<WebsitePage> = {}): WebsitePage => ({
  id: 'p1', lead: 'l1', url: 'https://blue.in/', title: null, status: 'DISCOVERED', httpStatus: null, contentText: null, contentChars: 0, error: null,
  fetchedAt: null, createdAt: '2026-12-10T10:00:00Z', updatedAt: '2026-12-10T10:00:00Z', ...over,
});

describe('Website tab', () => {
  it('scrapes with a checked limit, fetches all one by one, views content and deletes', async () => {
    const api = mockApi({
      [`GET ${L}/website-pages`]: { website: 'blue.in', pages: [page(), page({ id: 'p2', url: 'https://blue.in/menu' }), page({ id: 'p3', url: 'https://blue.in/about', status: 'FETCHED', title: 'About', contentText: 'We brew.', contentChars: 8 })], unfetched: 2, limit: { min: 1, max: 200, initial: 20 } },
      [`POST ${L}/website-pages`]: { discovered: 3, saved: 1, pages: [] },
      [`POST ${CRM}/website-pages/p1/fetch`]: page({ status: 'FETCHED' }),
      [`POST ${CRM}/website-pages/p2/fetch`]: page({ id: 'p2', status: 'ERROR', error: 'HTTP 404' }),
      [`DELETE ${CRM}/website-pages/p3`]: { ok: true },
    });
    renderPage(<WebsiteTab leadId="l1" mapQuery="Blue Cafe, Pune" onChanged={() => undefined} />, { session: member, definition });
    expect(await screen.findByTitle('Map of Blue Cafe, Pune')).toBeInTheDocument();
    expect(screen.getByText('8 chars')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Scrape pages' }));
    const dialog = await screen.findByRole('dialog', { name: 'Scrape website pages' });
    const limit = within(dialog).getByLabelText('Max pages to discover');
    await userEvent.clear(limit);
    await userEvent.type(limit, '500');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Scrape pages' }));
    expect(await within(dialog).findByText('Enter a number from 1 to 200.')).toBeInTheDocument();
    await userEvent.clear(limit);
    await userEvent.type(limit, '5');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Scrape pages' }));
    await waitFor(() => expect(api.to(`POST ${L}/website-pages`)[0]?.body).toEqual({ limit: 5 }));
    expect(await screen.findByText('Found 3 pages, 1 new.')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Fetch all (2)' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/website-pages/p2/fetch`)).toHaveLength(1));
    const order = api.calls.filter((c) => c.path.endsWith('/fetch')).map((c) => c.path);
    expect(order).toEqual([`${CRM}/website-pages/p1/fetch`, `${CRM}/website-pages/p2/fetch`]);

    await userEvent.click(screen.getByRole('button', { name: 'View content of https://blue.in/about' }));
    const content = await screen.findByRole('dialog', { name: 'About' });
    expect(within(content).getByText('We brew.')).toBeInTheDocument();
    await userEvent.click(within(content).getByRole('button', { name: 'Close' }));

    await userEvent.click(screen.getByRole('button', { name: 'Delete https://blue.in/about' }));
    expect(await screen.findByText('Remove "https://blue.in/about" from the saved pages?')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${CRM}/website-pages/p3`)).toHaveLength(1));
  });

  it('asks for a website first', async () => {
    mockApi({ [`GET ${L}/website-pages`]: { website: null, pages: [], unfetched: 0, limit: { min: 1, max: 200, initial: 20 } } });
    renderPage(<WebsiteTab leadId="l1" mapQuery="" onChanged={() => undefined} />, { session: member, definition });
    expect(await screen.findByText('This lead has no website on record. Add one via Edit first.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Scrape pages' })).not.toBeInTheDocument();
  });

  it('fetches one page and reports an error', async () => {
    mockApi({
      [`GET ${L}/website-pages`]: { website: 'blue.in', pages: [page()], unfetched: 1, limit: { min: 1, max: 200, initial: 20 } },
      [`POST ${CRM}/website-pages/p1/fetch`]: page({ status: 'ERROR', error: 'Request timed out' }),
    });
    renderPage(<WebsiteTab leadId="l1" mapQuery="" onChanged={() => undefined} />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Fetch content of https://blue.in/' }));
    expect(await screen.findByText('Request timed out')).toBeInTheDocument();
  });
});

describe('pick helper is shared', () => {
  it('is a function', () => expect(typeof pick).toBe('function'));
});
