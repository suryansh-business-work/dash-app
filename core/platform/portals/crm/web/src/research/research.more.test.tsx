import type { Job } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, score } from '../fixtures.ts';
import { Research } from '../Research.tsx';
import type { CandidateDetail, CandidateRow, DiscoveryList } from './api.ts';
import { discoveryError } from './api.ts';
import { CandidateDrawer } from './CandidateDrawer.tsx';
import { ApprovalOutcomes, ApproveDialog, RejectDialog } from './DecisionDialogs.tsx';
import { DiscoveriesPanel, DiscoveryDialog, DiscoveryJobCard } from './Discoveries.tsx';
import { AddCandidateDialog } from './ReviewQueue.tsx';

vi.setConfig({ testTimeout: 30_000 });

const R = `${CRM}/research`;
const noTypes = { ...definition, modules: definition.modules.filter((m) => m.id !== 'leads') };
const row = (over: Partial<CandidateRow> = {}): CandidateRow => ({
  id: 'c1', name: 'Green Studio', leadType: 'business', socialProfile: '', website: '', category: 'Yoga studio',
  city: 'Pune', area: 'Baner', phones: [], emails: [], score: 72, classification: '', tone: 'good',
  qualification: 'qualified', duplicates: 0, missingEvidence: 1, origin: 'discovery', status: 'new', job: 'j1', lead: null,
  createdAt: '2026-12-01T10:00:00Z', createdBy: 'mcp@acme.com', ...over,
});
const detail = (over: Partial<CandidateDetail> = {}): CandidateDetail => ({
  candidate: row(),
  facts: { city: '', area: '', address: '', category: '', phones: [], emails: [], website: '', socialProfile: '', description: '', company: '' },
  sources: [], duplicates: [], result: null, evidence: null, missing: [], skipped: [],
  outcome: 'Scored 72/100.', decision: { by: null, at: null, note: null, lead: null }, version: 1, ...over,
});
const job = (over: Partial<Job> = {}): Job => ({
  id: 'j1', kind: 'lead-discovery', label: 'Discover cafes', url: '/research', status: 'running', total: 5, succeeded: 2, failed: 0,
  percent: 0.4, failures: [], stats: {}, params: {}, result: null, errorMessage: '', startedBy: 'sam@acme.com', retryOf: null,
  createdAt: '2026-12-01T10:00:00Z', updatedAt: '2026-12-01T10:00:00Z', finishedAt: null, dismissed: false, mine: true, canCancel: true, ...over,
});
const list = (over: Partial<DiscoveryList> = {}): DiscoveryList => ({ jobs: [], total: 0, configured: true, cities: ['Pune'], defaults: {}, ...over });
const leadHref = (id: string) => `/o/acme/leads/${id}`;
const drawer = (id: string | null, over: Partial<Parameters<typeof CandidateDrawer>[0]> = {}) => {
  const props = { org: 'acme', id, onClose: vi.fn(), onApprove: vi.fn(), onReject: vi.fn(), onMerged: vi.fn(), leadHref, reloadKey: 0, ...over };
  return { props, ...renderPage(<CandidateDrawer {...props} />, { session: member, definition }) };
};

describe('discoveryError', () => {
  it('keeps the running-limit message, explains who may cancel, and turns a non-error into text', () => {
    expect(discoveryError(new Error('You already have 3 discoveries running.'))).toBe('You already have 3 discoveries running.');
    expect(discoveryError(new Error('Only the person who started it can cancel.'))).toBe('Only the person who started this discovery can cancel it.');
    expect(discoveryError('offline')).toBe('offline');
  });
});

describe('Candidate drawer', () => {
  it('shows a load error, also when the failure is not an Error', async () => {
    mockApi({ [`GET ${R}/candidates/c1`]: () => { throw 'network down'; } });
    drawer('c1');
    expect(await screen.findByText('network down')).toBeInTheDocument();
  });

  it('shows the server error message', async () => {
    mockApi({ [`GET ${R}/candidates/c1`]: { status: 404, body: { error: 'Candidate not found' } } });
    drawer('c1');
    expect(await screen.findByText('Candidate not found')).toBeInTheDocument();
  });

  it('shows every fact, source, the breakdown, the evidence, the skipped checks and the decision', async () => {
    const api = mockApi({
      [`GET ${R}/candidates/c1`]: detail({
        candidate: row({ classification: 'Hot', category: '', city: 'Pune' }),
        facts: {
          city: 'Pune', area: '', address: '1 MG Road', category: 'Cafe', phones: ['111'], emails: ['a@b.in'], website: 'https://green.in',
          socialProfile: 'https://instagram.com/green', description: 'A cafe.', company: '',
        },
        duplicates: [{ id: 'l1', name: 'Blue Cafe', matched: 'phone', value: '111' }, { id: 'l2', name: '', matched: 'email', value: 'a@b.in' }],
        sources: [
          { kind: 'maps', url: 'https://maps/x', title: 'On maps', text: 'Some text' },
          { kind: 'blog', url: 'https://blog/x', title: '', text: '' },
        ],
        result: {
          ...score,
          gates: [{ key: 'g1', name: 'Open', state: 'passed' }, { key: 'g2', name: 'Phone', state: 'failed' }, { key: 'g3', name: 'Reviews', state: 'pending' }],
          criteria: [
            { key: 'k1', name: 'Reach', max: 10, earned: 10, status: 'verified', mandatory: false, items: [
              { key: 'followers', criterionKey: 'k1', subKey: null, name: 'Followers', points: 10, earned: 10, status: 'verified', mandatory: false, autoCheck: '', guidance: '' },
            ] },
            { key: 'k2', name: 'Fit', max: 5, earned: 0, status: 'failed', mandatory: false, items: [] },
            { key: 'k3', name: 'Reviews', max: 5, earned: 0, status: 'pending', mandatory: false, items: [] },
          ],
        },
        evidence: {
          followers: { status: 'verified', evidence: '12k followers', source: 'https://instagram.com/green', notes: 'Checked by hand', by: 'sam@acme.com', at: '2026-12-02T10:00:00Z', via: 'manual' },
          rating: { status: 'failed', note: 'No rating', via: 'robot', by: 'mcp@acme.com' },
          hours: { status: 'odd' },
        },
        missing: [{ key: 'reviews', name: 'Reviews' }],
        skipped: [{ check: 'site', item: '', reason: 'Timed out', code: 'timeout' }, { check: 'maps', item: 'Hours', reason: 'No key', code: 'key' }],
        decision: { by: 'sam@acme.com', at: null, note: 'Looks fine', lead: null },
      }),
    });
    const { props } = drawer('c1');
    expect(await screen.findByText('Already in the CRM as 2 leads')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Blue Cafe' })).toHaveAttribute('href', '/o/acme/leads/l1');
    expect(screen.getByRole('link', { name: 'l2' })).toHaveAttribute('href', '/o/acme/leads/l2');
    api.set(`POST ${R}/merge`, { status: 400, body: { error: 'Shares nothing' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add missing details to l2' }));
    expect(await screen.findByText('Shares nothing')).toBeInTheDocument();
    expect(props.onMerged).not.toHaveBeenCalled();
    api.set(`POST ${R}/merge`, { lead: 'l1', name: 'Blue Cafe', filled: [] });
    fireEvent.click(screen.getByRole('button', { name: 'Add missing details to Blue Cafe' }));
    await waitFor(() => expect(props.onMerged).toHaveBeenCalled());
    expect(api.to(`POST ${R}/merge`).at(-1)!.body).toEqual({ lead: 'l1', candidate: 'c1' });
    expect(screen.getAllByText('Pune').length).toBeGreaterThan(1);
    expect(screen.getByText('1 MG Road')).toBeInTheDocument();
    expect(screen.getByText('111')).toBeInTheDocument();
    expect(screen.getByText('a@b.in')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'https://green.in' })).toBeInTheDocument();
    expect(screen.getByText('A cafe.')).toBeInTheDocument();
    expect(screen.getByText('blog')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'https://blog/x' })).toBeInTheDocument();
    expect(screen.getByText('Some text')).toBeInTheDocument();
    const gates = screen.getByLabelText('Gates');
    expect(within(gates).getByText('Open: passed')).toBeInTheDocument();
    expect(within(gates).getByText('Phone: failed')).toBeInTheDocument();
    expect(within(gates).getByText('Reviews: pending')).toBeInTheDocument();
    expect(screen.getByText('Followers · 10/10 · verified')).toBeInTheDocument();
    expect(screen.getByText('12k followers')).toBeInTheDocument();
    expect(screen.getByText('Manual')).toBeInTheDocument();
    expect(screen.getByText('robot')).toBeInTheDocument();
    expect(screen.getByText('No rating')).toBeInTheDocument();
    expect(screen.getByText('Checked by hand')).toBeInTheDocument();
    expect(screen.getByText(/^Recorded by sam@acme.com on /)).toBeInTheDocument();
    expect(screen.getByText('Recorded by mcp@acme.com')).toBeInTheDocument();
    expect(screen.getByText('rating')).toBeInTheDocument();
    expect(screen.getByText('hours')).toBeInTheDocument();
    expect(screen.getByText('site: Timed out')).toBeInTheDocument();
    expect(screen.getByText('Hours: No key')).toBeInTheDocument();
    expect(screen.getByText('Decided by sam@acme.com')).toBeInTheDocument();
    expect(screen.getByText('Looks fine')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Open the CRM lead' })).not.toBeInTheDocument();
  });

  it('shows the empty sections and a decision note alone, and hands Reject and Add to CRM back', async () => {
    mockApi({
      [`GET ${R}/candidates/c1`]: detail({ candidate: row({ category: '', city: '' }), evidence: {}, decision: { by: null, at: null, note: 'Parked', lead: null } }),
    });
    const { props } = drawer('c1');
    expect(await screen.findByText('No source pages.')).toBeInTheDocument();
    expect(screen.getByText('No evidence recorded yet.')).toBeInTheDocument();
    expect(screen.getByText('—')).toBeInTheDocument();
    expect(screen.getByText('Parked')).toBeInTheDocument();
    expect(screen.queryByText(/Decided by/)).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Reject' }));
    expect(props.onReject).toHaveBeenCalledWith('c1');
    await userEvent.click(screen.getByRole('button', { name: 'Add to CRM' }));
    expect(props.onApprove).toHaveBeenCalledWith('c1');
  });

  it('ignores an answer that arrives after the drawer moved on', async () => {
    let answer: (v: Response) => void = () => undefined;
    let fail: (e: unknown) => void = () => undefined;
    const first = vi.fn(() => new Promise<Response>((resolve) => { answer = resolve; }));
    const second = vi.fn(() => new Promise<Response>((_, reject) => { fail = reject; }));
    vi.stubGlobal('fetch', vi.fn((url: string) => (url.endsWith('/c1') ? first() : second())));
    const { rerender, props } = drawer('c1');
    rerender(<CandidateDrawer {...props} id="c2" />);
    rerender(<CandidateDrawer {...props} id={null} />);
    await act(async () => {
      answer(new Response(JSON.stringify(detail()), { status: 200 }));
      fail(new Error('late failure'));
    });
    expect(screen.queryByText('Green Studio')).not.toBeInTheDocument();
    expect(screen.queryByText('late failure')).not.toBeInTheDocument();
  });
});

describe('Decision dialogs', () => {
  it('refuses a reason that is too long, and adds even unqualified candidates', async () => {
    const onApprove = vi.fn(async () => undefined);
    const onClose = vi.fn();
    renderPage(<ApproveDialog count={2} onClose={onClose} onApprove={onApprove} />, { session: member, definition });
    const dialog = screen.getByRole('dialog', { name: 'Add 2 candidates to the CRM?' });
    fireEvent.change(within(dialog).getByLabelText('Reason (optional)'), { target: { value: 'x'.repeat(301) } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add 2 to CRM' }));
    expect(await within(dialog).findByText('Keep the reason under 300 characters.')).toBeInTheDocument();
    expect(onApprove).not.toHaveBeenCalled();
    fireEvent.change(within(dialog).getByLabelText('Reason (optional)'), { target: { value: ' ok ' } });
    await userEvent.click(within(dialog).getByRole('checkbox', { name: 'Add even if not qualified' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add 2 to CRM' }));
    await waitFor(() => expect(onApprove).toHaveBeenCalledWith(true, 'ok'));
  });

  it('refuses a long rejection reason', async () => {
    const onReject = vi.fn(async () => undefined);
    renderPage(<RejectDialog count={1} onClose={vi.fn()} onReject={onReject} />, { session: member, definition });
    const dialog = screen.getByRole('dialog', { name: 'Reject 1 candidates?' });
    fireEvent.change(within(dialog).getByLabelText('Reason (optional)'), { target: { value: 'y'.repeat(301) } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Reject 1' }));
    expect(await within(dialog).findByText('Keep the reason under 300 characters.')).toBeInTheDocument();
    expect(onReject).not.toHaveBeenCalled();
  });

  it('shows a partial approval with unknown outcomes and unnamed candidates', () => {
    renderPage(
      <ApprovalOutcomes
        result={{ added: 0, total: 2, outcomes: [
          { id: 'c1', name: '', outcome: 'duplicate', message: 'Already there.', lead: null },
          { id: 'c2', name: 'Odd', outcome: 'weird' as 'added', message: 'Unknown.', lead: null },
        ] }}
        leadHref={leadHref}
        onClose={vi.fn()}
      />,
      { session: member, definition },
    );
    const outcomes = screen.getByLabelText('Approval outcomes');
    expect(within(outcomes).getByText('0 of 2 added to the CRM')).toBeInTheDocument();
    expect(within(outcomes).getByText('c1')).toBeInTheDocument();
    expect(within(outcomes).getByText('Duplicate')).toBeInTheDocument();
    expect(within(outcomes).getByText('weird')).toBeInTheDocument();
    expect(within(outcomes).queryByRole('link')).not.toBeInTheDocument();
  });
});

describe('Discovery card', () => {
  const card = (j: Job, onCancel = vi.fn(async () => undefined), onRetry = vi.fn(async () => undefined)) =>
    renderPage(<DiscoveryJobCard job={j} onShow={vi.fn()} onCancel={onCancel} onRetry={onRetry} />, { session: member, definition });

  it('copes with a job that has no params or stats, an unknown status and no total', () => {
    card(job({ status: 'queued' as Job['status'], total: 0, params: null as unknown as Job['params'], stats: null as unknown as Job['stats'] }));
    expect(screen.getByText('queued')).toBeInTheDocument();
    expect(screen.getByText('Searches: 0 of 0')).toBeInTheDocument();
    expect(screen.getByText('Found: 0')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Progress' })).toHaveAttribute('aria-valuenow', '0');
  });

  it('shows the request, the plan, the planned search count, the error and the failures', () => {
    card(job({
      status: 'failed', finishedAt: '2026-12-01T11:00:00Z', failed: 1, errorMessage: 'Provider down',
      failures: [{ id: 's1', message: 'timeout' }] as Job['failures'],
      params: { request: { leadType: 'business', city: 'Pune', area: '', category: 'cafe', keywords: 'vegan', targetCount: 5, minScore: 50, sources: [], aiEvidence: false }, sources: ['maps', 'rss'], searches: [{ query: 'a', source: 'maps' }, { query: 'b', source: 'maps' }], planNote: 'Two searches planned.' },
    }));
    const request = screen.getByLabelText('Request');
    expect(within(request).getByText('Pune')).toBeInTheDocument();
    expect(within(request).getByText('cafe')).toBeInTheDocument();
    expect(within(request).getByText('Keywords: vegan')).toBeInTheDocument();
    expect(within(request).getByText('Score 50+')).toBeInTheDocument();
    expect(within(request).getByText('Maps search')).toBeInTheDocument();
    expect(within(request).getByText('rss')).toBeInTheDocument();
    expect(screen.getByText('Searches: 0 of 2')).toBeInTheDocument();
    expect(screen.getByText('Two searches planned.')).toBeInTheDocument();
    expect(screen.getByText('Provider down').closest('[role="alert"]')).toHaveClass('MuiAlert-colorError');
    expect(screen.getByText('1 searches failed')).toBeInTheDocument();
    expect(screen.getByText('s1: timeout')).toBeInTheDocument();
    expect(screen.getByText(/· finished /)).toBeInTheDocument();
  });

  it('shows an informational note on a job that did not fail, and a request with no extras', () => {
    card(job({ status: 'completed', errorMessage: 'Stopped early', params: { request: { leadType: 'business', city: 'Pune', area: 'Baner', category: '', keywords: '', targetCount: 5, minScore: null, sources: [], aiEvidence: false } } }));
    expect(screen.getByText('Stopped early').closest('[role="alert"]')).toHaveClass('MuiAlert-colorInfo');
    expect(within(screen.getByLabelText('Request')).getByText('Baner, Pune')).toBeInTheDocument();
    expect(screen.queryByText(/Score .*\+/)).not.toBeInTheDocument();
  });

  it('shows why a cancel or a retry failed', async () => {
    card(job(), vi.fn(async () => { throw new Error('Only the person who started this can cancel'); }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByText('Only the person who started this discovery can cancel it.')).toBeInTheDocument();
  });
});

describe('Discovery dialog', () => {
  it('picks the lead type, sources and AI switch, and explains a start failure', async () => {
    const api = mockApi({ [`POST ${R}/discoveries`]: { status: 400, body: { error: 'That discovery is still running.' } } });
    renderPage(<DiscoveryDialog org="acme" data={list({ defaults: { business: ['maps', 'web'] } })} onClose={vi.fn()} onStarted={vi.fn()} />, { session: member, definition });
    const dialog = screen.getByRole('dialog', { name: 'Discover leads' });
    expect(within(dialog).getByText("None ticked: this lead type's default (Maps search and web).")).toBeInTheDocument();
    const types = definition.optionLists!.find((l) => l.id === 'lead-types')!.options;
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Lead type' }));
    await userEvent.click(await screen.findByRole('option', { name: types[1]!.label }));
    expect(within(dialog).getByText("None ticked: this lead type's default (social profiles).")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    await userEvent.click(within(dialog).getByRole('checkbox', { name: 'Maps search' }));
    await userEvent.click(within(dialog).getByRole('checkbox', { name: 'Social profiles' }));
    await userEvent.click(within(dialog).getByRole('checkbox', { name: 'Maps search' }));
    await userEvent.click(within(dialog).getByRole('switch', { name: /Read evidence with AI/ }));
    fireEvent.change(within(dialog).getByRole('combobox', { name: 'City' }), { target: { value: 'Pune' } });
    fireEvent.change(within(dialog).getByLabelText('Area or locality'), { target: { value: 'Baner' } });
    fireEvent.change(within(dialog).getByLabelText('Category'), { target: { value: 'cafe' } });
    fireEvent.change(within(dialog).getByLabelText('Keywords'), { target: { value: 'vegan' } });
    fireEvent.change(within(dialog).getByLabelText('Minimum score'), { target: { value: '60' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start discovery' }));
    expect(await within(dialog).findByText('That discovery is still running. Cancel it first or wait for it to finish.')).toBeInTheDocument();
    expect(api.to(`POST ${R}/discoveries`)[0]?.body).toEqual({
      leadType: types[1]!.value, city: 'Pune', area: 'Baner', category: 'cafe', keywords: 'vegan', targetCount: 20, minScore: 60, sources: ['social'], aiEvidence: false,
    });
  });

  it('refuses an empty count and works without any lead types', async () => {
    renderPage(<DiscoveryDialog org="acme" data={list()} onClose={vi.fn()} onStarted={vi.fn()} />, { session: member, definition: noTypes });
    const dialog = screen.getByRole('dialog', { name: 'Discover leads' });
    fireEvent.change(within(dialog).getByRole('combobox', { name: 'City' }), { target: { value: 'Pune' } });
    fireEvent.change(within(dialog).getByLabelText(/How many leads/), { target: { value: ' ' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start discovery' }));
    expect(await within(dialog).findByText('Enter a whole number from 1 to 100')).toBeInTheDocument();
  });
});

describe('Discoveries panel', () => {
  it('shows a load error', async () => {
    mockApi({ [`GET ${R}/discoveries`]: { status: 500, body: { error: 'Server down' } } });
    renderPage(<DiscoveriesPanel org="acme" onShow={vi.fn()} />, { session: member, definition });
    expect(await screen.findByText('Server down')).toBeInTheDocument();
  });

  it('polls while a discovery runs, starts one and closes the dialog', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const onShow = vi.fn();
      const api = mockApi({
        [`GET ${R}/discoveries`]: list({ jobs: [job()], total: 1 }),
        [`POST ${R}/discoveries`]: { job: job({ id: 'j2' }), plan: {} },
        [`POST ${R}/discoveries/j1/cancel`]: job({ status: 'cancelled' }),
      });
      renderPage(<DiscoveriesPanel org="acme" onShow={onShow} />, { session: member, definition });
      const card = await screen.findByLabelText('Discover cafes');
      await act(async () => { await vi.advanceTimersByTimeAsync(10_500); });
      await waitFor(() => expect(api.to(`GET ${R}/discoveries`).length).toBeGreaterThan(1));
      fireEvent.click(within(card).getByRole('button', { name: 'Show candidates' }));
      expect(onShow).toHaveBeenCalledWith('j1');
      fireEvent.click(screen.getByRole('button', { name: 'Discover leads' }));
      fireEvent.click(within(screen.getByRole('dialog', { name: 'Discover leads' })).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      fireEvent.click(await screen.findByRole('button', { name: 'Discover leads' }));
      const dialog = screen.getByRole('dialog', { name: 'Discover leads' });
      fireEvent.change(within(dialog).getByRole('combobox', { name: 'City' }), { target: { value: 'Pune' } });
      fireEvent.click(within(dialog).getByRole('button', { name: 'Start discovery' }));
      await waitFor(() => expect(api.to(`POST ${R}/discoveries`)).toHaveLength(1));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('Review queue extras', () => {
  const page = () => renderPage(<Research title="Lead research" />, { session: member, definition, path: '/o/acme/research' });

  it('shows a row with no place, an unknown origin and no classification; opens it by row click and closes the drawer', async () => {
    mockApi({
      [`GET ${R}/candidates`]: { rows: [row({ area: '', city: '', origin: 'robot' as 'mcp', socialProfile: 'https://instagram.com/g' })], total: 1 },
      [`GET ${R}/candidates/c1`]: detail(),
    });
    page();
    const table = await screen.findByRole('table', { name: 'Lead candidates' });
    const cells = within(table).getAllByRole('row')[1]!;
    expect(within(cells).getByText('robot')).toBeInTheDocument();
    expect(within(cells).getAllByText('—').length).toBeGreaterThan(1);
    expect(within(cells).getByRole('link', { name: 'Social profile' })).toHaveAttribute('href', 'https://instagram.com/g');
    await userEvent.click(within(cells).getByText('Green Studio'));
    expect(await screen.findByLabelText('Outcome')).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByLabelText('Outcome')).not.toBeInTheDocument());
  });

  it('exports the contacts column as the text it shows', async () => {
    const blobs: Blob[] = [];
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: vi.fn((b: Blob) => { blobs.push(b); return 'blob:x'; }), revokeObjectURL: vi.fn() }));
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
    mockApi({ [`GET ${R}/candidates`]: { rows: [row({ phones: ['111', '222'], emails: ['a@b.in'] })], total: 1 } });
    page();
    await screen.findByRole('table', { name: 'Lead candidates' });
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: /^CSV: this page/ }));
    await waitFor(() => expect(blobs).toHaveLength(1));
    expect(await blobs[0]!.text()).toContain('111 · a@b.in +1 more');
  });

  it('adds and rejects selected rows in bulk, and closes the dialogs and the outcomes', async () => {
    const api = mockApi({
      [`GET ${R}/candidates`]: { rows: [row(), row({ id: 'c2', name: 'Blue Studio' })], total: 2 },
      [`POST ${R}/approve`]: { added: 2, total: 2, outcomes: [] },
      [`POST ${R}/reject`]: { rejected: 1, total: 1, outcomes: [] },
    });
    page();
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select Green Studio' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Blue Studio' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add to CRM' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Add 2 candidates to the CRM?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Add to CRM' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Add 2 candidates to the CRM?' })).getByRole('button', { name: 'Add 2 to CRM' }));
    await waitFor(() => expect(api.to(`POST ${R}/approve`)).toHaveLength(1));
    expect(api.to(`POST ${R}/approve`)[0]?.body).toEqual({ ids: ['c1', 'c2'], allowUnqualified: false, note: '' });
    const outcomes = await screen.findByLabelText('Approval outcomes');
    await userEvent.click(within(outcomes).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByLabelText('Approval outcomes')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Reject' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Reject 2 candidates?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Reject' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Reject 2 candidates?' })).getByRole('button', { name: 'Reject 2' }));
    await waitFor(() => expect(api.to(`POST ${R}/reject`)).toHaveLength(1));
    expect(await screen.findByText('1 candidates rejected.')).toBeInTheDocument();
  });

  it('saves a hand-added candidate with its source page when nothing matches', async () => {
    const api = mockApi({
      [`GET ${R}/candidates`]: { rows: [], total: 0 },
      [`POST ${R}/check-duplicates`]: { duplicates: [], queued: [], isDuplicate: false },
      [`POST ${R}/candidates`]: { saved: [{ id: 'c3', name: 'Red', status: 'new', duplicates: [] }], duplicates: [], alreadyQueued: [], refused: [], counts: { saved: 1, duplicates: 0, alreadyQueued: 0, refused: 0 } },
    });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Add candidate' }));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Add candidate' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Add candidate' }));
    const dialog = screen.getByRole('dialog', { name: 'Add candidate' });
    const fill = (label: string, value: string) => fireEvent.change(within(dialog).getByRole('textbox', { name: label }), { target: { value } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Location' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Contact' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Source and notes' }));
    fill('Name', 'Red Cafe');
    fill('City', 'Pune');
    fill('Area', 'Baner');
    fill('Category', 'Cafe');
    fill('Phones', '111; 222');
    fill('Emails', 'a@b.in');
    fill('Website', 'https://red.in');
    fill('Social profile', '@red');
    fill('Found on', 'https://maps/red');
    fill('Description', 'Nice');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add candidate' }));
    await waitFor(() => expect(api.to(`POST ${R}/candidates`)).toHaveLength(1));
    expect((api.to(`POST ${R}/candidates`)[0]?.body as { candidates: unknown[] }).candidates[0]).toEqual({
      name: 'Red Cafe', leadType: 'business', city: 'Pune', area: 'Baner', category: 'Cafe', description: 'Nice', phones: ['111', '222'], emails: ['a@b.in'],
      website: 'https://red.in', socialProfile: '@red', sources: [{ kind: 'manual', url: 'https://maps/red', title: '', text: '' }],
    });
    expect(await screen.findByText('1 saved, 0 already in the CRM.')).toBeInTheDocument();
  });
});

describe('Add candidate dialog', () => {
  const open = (routes: Record<string, unknown>, def = definition) => {
    const api = mockApi(routes);
    const onSaved = vi.fn();
    renderPage(<AddCandidateDialog org="acme" onClose={vi.fn()} onSaved={onSaved} />, { session: member, definition: def });
    const dialog = screen.getByRole('dialog', { name: 'Add candidate' });
    fireEvent.change(within(dialog).getByRole('textbox', { name: 'Name' }), { target: { value: 'Red Cafe' } });
    return { api, dialog, onSaved };
  };

  it('warns about a candidate already in the queue', async () => {
    const { dialog } = open({ [`POST ${R}/check-duplicates`]: { duplicates: [], queued: [{ id: 'c9', name: 'Red Again' }], isDuplicate: false } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add candidate' }));
    expect(await within(dialog).findByText('Already known: Red Again (in the queue).')).toBeInTheDocument();
  });

  it('saves when the duplicate check fails, and shows why the server refused it', async () => {
    const { api, dialog, onSaved } = open({
      [`POST ${R}/check-duplicates`]: { status: 500, body: { error: 'down' } },
      [`POST ${R}/candidates`]: { saved: [], duplicates: [], alreadyQueued: [], refused: [{ name: 'Red Cafe', problems: ['Add a phone.', 'Add a city.'] }], counts: { saved: 0, duplicates: 0, alreadyQueued: 0, refused: 1 } },
    }, noTypes);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add candidate' }));
    expect(await within(dialog).findByText('Add a phone. Add a city.')).toBeInTheDocument();
    expect((api.to(`POST ${R}/candidates`)[0]?.body as { candidates: Array<{ leadType: string; sources: unknown[] }> }).candidates[0]).toMatchObject({ leadType: '', sources: [] });
    expect(onSaved).not.toHaveBeenCalled();
  });

  it('says when the candidate is already queued', async () => {
    const { dialog } = open({
      [`POST ${R}/check-duplicates`]: { duplicates: [], queued: [], isDuplicate: false },
      [`POST ${R}/candidates`]: { saved: [], duplicates: [], alreadyQueued: [{ name: 'Red Cafe', candidate: 'c9', queuedAs: 'Red Cafe Pune' }], refused: [], counts: { saved: 0, duplicates: 0, alreadyQueued: 1, refused: 0 } },
    });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add candidate' }));
    expect(await within(dialog).findByText('Already in the queue as Red Cafe Pune.')).toBeInTheDocument();
  });

  it('picks another lead type', async () => {
    const types = definition.optionLists!.find((l) => l.id === 'lead-types')!.options;
    const { api, dialog } = open({
      [`POST ${R}/check-duplicates`]: { duplicates: [], queued: [], isDuplicate: false },
      [`POST ${R}/candidates`]: { saved: [], duplicates: [], alreadyQueued: [], refused: [], counts: { saved: 0, duplicates: 0, alreadyQueued: 0, refused: 0 } },
    });
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Lead type' }));
    await userEvent.click(await screen.findByRole('option', { name: types[1]!.label }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add candidate' }));
    await waitFor(() => expect(api.to(`POST ${R}/candidates`)).toHaveLength(1));
    expect((api.to(`POST ${R}/candidates`)[0]?.body as { candidates: Array<{ leadType: string }> }).candidates[0]?.leadType).toBe(types[1]!.value);
  });
});
