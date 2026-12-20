import { checkForm, mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { Brief, Figures, Review, Settings } from './api.ts';
import { took } from './Joining.tsx';
import { PartnerOnboarding } from './PartnerOnboarding.tsx';
import { settingsSchema } from './schemas.ts';

const brief: Brief = {
  id: 'c1', version: 3, kind: 'application', status: 'open', email: 'gita@rao.test', partner: '', owner: '', createdAt: '2026-12-01T10:00:00Z', since: '2026-12-01T10:00:00Z',
  decidedAt: null, late: true, number: 'P-0001', title: 'Rao Foods', name: 'Gita Rao', company: 'Rao Foods', about: 'supplier',
};
const review: Review = {
  ...brief, answers: [{ label: 'Years', value: '4' }], files: [{ id: 'f1', name: 'a.pdf' }], filesAt: 'https://client.test/api/o/acme/files/', phone: '+91 98', consentAt: '2026-12-01T10:00:00Z',
  consentText: 'Keep it', note: '', reason: '', aboutLabel: 'Supplier', mine: false, matches: [{ id: 'p1', name: 'Rao', status: 'paused' }], before: [{ ...brief, id: 'c0', number: 'P-0000', status: 'declined' }],
  thread: [{ from: 'team', by: 'olga@acme.com', text: 'How many people?', at: '2026-12-02T10:00:00Z' }],
  history: [{ at: '2026-12-01T10:00:00Z', by: '', did: 'sent', text: '' }, { at: '2026-12-02T10:00:00Z', by: 'olga@acme.com', did: 'ask', text: 'How many people?' }],
  checklist: [{ key: 'call', label: 'Called them', required: true, by: null }, { key: 'visit', label: 'Visited', required: false, by: 'olga@acme.com' }],
};
const at = '/api/o/acme/admin/partner-cases';
const queue = (items: Brief[], more = {}) => ({ items, total: items.length, pageSize: 25, todo: { application: 1, document: 0, service: 0, support: 0 }, ...more });
const show = (path = '/o/acme', role: 'owner' | 'member' = 'owner') => renderPage(<PartnerOnboarding title="Partner onboarding" />, { session: sessionAs('admin', role), path });
const dialog = async () => within(await screen.findByRole('dialog'));

describe('partner onboarding', () => {
  it('keeps what applicants told from plain members', () => {
    const api = mockApi({});
    show('/o/acme', 'member');
    expect(screen.getByText(/Only organization owners and admins see/)).toBeInTheDocument();
    expect(api.calls).toEqual([]);
  });

  it('lists what waits, with filters and pages', async () => {
    const api = mockApi({ [`GET ${at}`]: queue([brief, { ...brief, id: 'c2', number: 'P-0002', owner: 'olga@acme.com', late: false }], { total: 60 }), [`GET ${at}/c1`]: review });
    show();
    expect(await screen.findByText('P-0002 Rao Foods')).toBeInTheDocument();
    expect(screen.getAllByText('Late')).toHaveLength(1);
    expect(Object.fromEntries(api.calls[0]!.query)).toEqual({ state: 'todo', page: '1' });
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(api.calls.at(-1)!.query.get('page')).toBe('2'));
    await userEvent.click(screen.getByLabelText('Kind'));
    await userEvent.click(await screen.findByRole('option', { name: 'Application (1)' }));
    await userEvent.click(screen.getByLabelText('State'));
    await userEvent.click(await screen.findByRole('option', { name: 'All' }));
    api.set(`GET ${at}`, queue([]));
    await userEvent.type(screen.getByLabelText('Search'), 'rao');
    expect(await screen.findByText('No requests here.')).toBeInTheDocument();
    expect(Object.fromEntries(api.calls.at(-1)!.query)).toEqual({ kind: 'application', q: 'rao', page: '1' });
    api.set(`GET ${at}`, { status: 500, body: { error: 'Broken' } });
    await userEvent.type(screen.getByLabelText('Search'), 'x');
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });

  it('reviews an application: takes it, ticks the checks, notes, asks and approves', async () => {
    const api = mockApi({ [`GET ${at}`]: queue([brief]), [`GET ${at}/c1`]: review, [`GET ${at}/c0`]: { ...review, id: 'c0', number: 'P-0000', status: 'declined', before: [], thread: [], checklist: [], files: [], consentText: '', aboutLabel: null } });
    let now = review;
    api.set(`POST ${at}/c1`, ({ body }: { body: unknown }) => {
      const { action } = body as { action: string };
      now = { ...now, version: now.version + 1, ...(action === 'take' && { owner: 'asha@acme.com', status: 'in-review' }), ...(action === 'approve' && { status: 'approved' }) };
      return now;
    });
    const sent = () => api.to(`POST ${at}/c1`).map((c) => c.body);
    show();
    await userEvent.click(await screen.findByRole('row', { name: 'Open P-0001 Rao Foods' }));
    const d = await dialog();
    expect(await d.findByRole('heading', { name: 'P-0001 Rao Foods' })).toBeInTheDocument();
    expect(d.getByRole('link', { name: 'a.pdf' })).toHaveAttribute('href', 'https://client.test/api/o/acme/files/f1');
    for (const text of ['+91 98', 'Supplier', '4', /nobody looks after it yet/, /gita@rao.test · Sent it/]) expect(d.getByText(text)).toBeInTheDocument();
    await userEvent.click(d.getByRole('button', { name: 'Look after it' }));
    expect(await d.findByText(/looked after by asha@acme.com/)).toBeInTheDocument();
    await userEvent.click(d.getByRole('checkbox', { name: 'Called them' }));
    await waitFor(() => expect(sent()).toHaveLength(2));
    await userEvent.type(d.getByLabelText('Note'), 'Good food');
    await userEvent.click(d.getByRole('button', { name: 'Save the note' }));
    await waitFor(() => expect(sent()).toHaveLength(3));
    await userEvent.click(d.getByRole('button', { name: 'Save and tell them' }));
    expect(await d.findByText('Choose what to do.')).toBeInTheDocument();
    await userEvent.click(d.getByRole('radio', { name: 'Decline' }));
    await userEvent.click(d.getByRole('button', { name: 'Save and tell them' }));
    expect(await d.findByText('Say why, the person reads it.')).toBeInTheDocument();
    await userEvent.click(d.getByRole('radio', { name: 'Write to them' }));
    await userEvent.type(d.getByLabelText('Message'), 'Hello');
    await userEvent.click(d.getByRole('button', { name: 'Save and tell them' }));
    expect(await screen.findByText('Saved. The person gets an email.')).toBeInTheDocument();
    await userEvent.click(d.getByRole('radio', { name: 'Approve' }));
    await userEvent.click(d.getByLabelText('Partner'));
    await userEvent.click(await screen.findByRole('option', { name: 'Add to Rao' }));
    await userEvent.click(d.getByRole('button', { name: 'Save and tell them' }));
    expect(await d.findByText('Approved')).toBeInTheDocument();
    expect(sent()).toEqual([
      { action: 'take', version: 3 }, { action: 'check', key: 'call', done: true, version: 4 }, { action: 'note', text: 'Good food', version: 5 },
      { action: 'reply', text: 'Hello', version: 6 }, { action: 'approve', text: '', partner: 'p1', version: 7 },
    ]);
    expect(d.queryByRole('form', { name: 'Your answer' })).toBeNull();
    await userEvent.click(d.getByRole('button', { name: /P-0000/ }));
    expect(await (await dialog()).findByRole('heading', { name: 'P-0000 Rao Foods' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('closes a question, and says what went wrong', async () => {
    const support: Review = { ...review, kind: 'support', checklist: [], matches: [], answers: [] };
    const api = mockApi({ [`GET ${at}`]: queue([]), [`GET ${at}/c1`]: { status: 500, body: { error: 'Broken' } }, [`POST ${at}/c1`]: { status: 409, body: { error: 'Someone else changed this.' } } });
    show('/o/acme?request=c1');
    const d = await dialog();
    expect(await d.findByText('Broken')).toBeInTheDocument();
    api.set(`GET ${at}/c1`, support);
    await userEvent.click(d.getByRole('button', { name: 'Try again' }));
    await userEvent.click(await d.findByRole('button', { name: 'Look after it' }));
    expect(await screen.findByText('Someone else changed this.')).toBeInTheDocument();
    expect(d.queryByRole('radio', { name: 'Approve' })).toBeNull();
    expect(d.getByRole('radio', { name: 'Close it' })).toBeInTheDocument();
  });

  it('lets nobody answer their own request', async () => {
    mockApi({ [`GET ${at}`]: queue([]), [`GET ${at}/c1`]: { ...review, mine: true } });
    show('/o/acme?request=c1');
    const d = await dialog();
    expect(await d.findByText(/This is your own request/)).toBeInTheDocument();
    expect(d.getByRole('checkbox', { name: 'Called them' })).toBeDisabled();
    expect(d.queryByRole('form')).toBeNull();
  });

  it('shows how it goes', async () => {
    const figures: Figures = { days: 30, came: 4, stages: { approved: 3, declined: 1 }, approvedPercent: 75, hoursToDecide: 5.5, late: 2, kinds: [{ label: 'Supplier', count: 4 }], byDay: [{ day: '2026-12-01', count: 4 }],
      meetings: { total: 3, left: 1, items: [{ at: '2026-12-01T10:00:00Z', what: 'Onboarding call', name: 'Asha', status: 'pending' }, { at: '2026-12-01T11:00:00Z', what: 'Visit', name: '', status: 'new' }] } };
    const api = mockApi({ [`GET ${at}/figures`]: figures });
    const first = show('/o/acme?selectedtab=figures');
    expect(await screen.findByText('75%')).toBeInTheDocument();
    expect(screen.getByText('5.5 hours')).toBeInTheDocument();
    expect(screen.getByText('3 of 4')).toBeInTheDocument();
    expect(screen.getByText('1 still to come')).toBeInTheDocument();
    expect(screen.getByText('Onboarding call · Asha').closest('li')).toHaveTextContent('Not confirmed');
    expect(screen.getByText('Visit').closest('li')).toHaveTextContent('new');
    expect(screen.getByText('And 1 more.')).toBeInTheDocument();
    expect(api.calls.at(-1)!.query.get('tz')).toBeTruthy();
    await userEvent.click(screen.getByLabelText('Days'));
    api.set(`GET ${at}/figures`, { ...figures, came: 0, stages: {}, approvedPercent: null, hoursToDecide: null, kinds: [], meetings: { total: 0, left: 0, items: [] } });
    await userEvent.click(await screen.findByRole('option', { name: 'Last 90 days' }));
    expect(await screen.findAllByText('No applications in these days.')).toHaveLength(2);
    expect(screen.getByText('No meetings today. They come from Bookings.')).toBeInTheDocument();
    expect(api.calls.at(-1)!.query.get('days')).toBe('90');
    expect([took(48), took(60)]).toEqual(['2 days', '3 days']);
    first.unmount();
    api.set(`GET ${at}/figures`, { status: 500, body: { error: 'Broken' } });
    show('/o/acme?selectedtab=figures');
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });

  it('saves what the organization asks', async () => {
    const path = '/api/o/acme/admin/partner-settings';
    const kept: Settings = {
      open: false, area: false, word: 'Partner', words: 'Partners', title: 'Become a partner', intro: '', consent: '', questions: [], filesHint: '', papers: [], checklist: [],
      reapplyDays: 30, answerDays: 3, meetings: '', version: 0, kinds: [{ value: 'supplier', label: 'Supplier' }], page: 'https://client.test/apply/acme',
    };
    const api = mockApi({ [`GET ${path}`]: { status: 500, body: { error: 'Broken' } } });
    show('/o/acme?selectedtab=settings');
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    api.set(`GET ${path}`, kept);
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('link', { name: 'https://client.test/apply/acme' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('switch', { name: 'People outside can apply' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText(/Say what applicants agree to/)).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/What applicants agree to/), 'We keep it');
    await userEvent.click(screen.getByRole('button', { name: 'Add a question' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Question' }), 'Size');
    await userEvent.click(screen.getByLabelText('Answered with'));
    await userEvent.click(await screen.findByRole('option', { name: 'One of a list' }));
    await userEvent.type(await screen.findByLabelText('Answers to choose from'), 'Small{Enter}Big{Enter}');
    await userEvent.click(screen.getByRole('button', { name: 'Add a document' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Document' }), 'Tax paper');
    await userEvent.click(screen.getByRole('button', { name: 'Add a check' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Check' }), 'Called them');
    api.set(`PUT ${path}`, { ...kept, version: 1 });
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${path}`)[0]!.body).toMatchObject({
      open: true, version: 0, consent: 'We keep it', questions: [{ key: '', label: 'Size', type: 'select', options: ['Small', 'Big'], required: false }],
      papers: [{ key: '', label: 'Tax paper', required: true }], checklist: [{ key: '', label: 'Called them', required: true }],
    });
  });

  it('checks the questions as the server does', () => {
    const q = (type: string, options: string[]) => ({ key: '', label: 'x', type, required: false, options, help: '' });
    const all = { open: false, area: false, word: 'a', words: 'b', title: 'c', questions: [q('select', ['one']), q('select', ['a', 'x'.repeat(101)]), q('text', ['left'])], papers: [], checklist: [], reapplyDays: '400', answerDays: '0' };
    expect(Object.keys(checkForm(settingsSchema, all).errors).sort()).toEqual(['answerDays', 'questions.0.options', 'questions.1.options', 'reapplyDays']);
    const good = checkForm(settingsSchema, { ...all, questions: [q('text', ['left'])], reapplyDays: '0', answerDays: '1' });
    expect(good.value?.questions[0]?.options).toEqual([]);
  });
});
