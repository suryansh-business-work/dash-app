import { formatDate, formatDateTime } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Paper, PaperText, Policy, PolicyText } from './desk.ts';
import { definition, ME, member } from './fixtures.ts';
import { Policies } from './Policies.tsx';

const P = `${ME}/policies`;
const policy = (id: string, over: Partial<Policy> = {}): Policy => ({
  id, title: `Policy ${id}`, category: 'acceptable-use', revision: 2, effectiveDate: '2026-12-01', waits: false, changed: false, message: null, answerBy: null, acceptedAt: null, signedName: null, ...over,
});
const paper = (id: string, over: Partial<Paper> = {}): Paper => ({ id, title: `Paper ${id}`, kind: 'contract', status: 'sent', message: null, sentAt: '2026-12-02T08:00:00.000Z', answerBy: null, closedAt: null, here: false, answer: null, ...over });
const wording = (p: Paper, over: Partial<PaperText> = {}): PaperText => ({
  ...p, number: 'CTR-000001', facts: [['With', 'Acme Corp']], content: 'You work from Monday.', fingerprint: 'f1', signerName: 'Asha Rao', designation: null,
  signatures: [{ name: 'Ravi Iyer', designation: 'HR Head', signedAt: '2026-12-03T08:00:00.000Z' }, { name: 'Asha Rao', designation: '', signedAt: null }], ...over,
});
const text = (p: Policy, content = 'Lock your screen.\nAlways.'): PolicyText => ({ ...p, content, contentHash: 'h1' });
const page = (at = '/o/acme/policies') => renderPage(<Policies title="Policies and papers" />, { definition, session: member, path: at });

/** A panel with an inline form still asks after it was sent: answer it when it does. */
const discardTyped = async () => {
  const yes = screen.queryByRole('button', { name: 'Yes, close' });
  if (yes) await userEvent.click(yes);
};

describe('Policies and papers', () => {
  afterEach(() => vi.useRealTimers());

  it('reads a policy and accepts it with a name', async () => {
    const waits = policy('a', { waits: true, message: 'Please by Friday', answerBy: '2026-12-31' });
    const api = mockApi({ [`GET ${P}`]: { policies: [waits], papers: [] }, [`GET ${P}/a`]: text(waits), [`POST ${P}/a/accept`]: { status: 409, body: { error: 'The wording changed a moment ago. Read it again' } } });
    page();
    expect(await screen.findByText('1 policy waits for you. Read it, then accept it with your name.')).toBeInTheDocument();
    for (const t of ['To accept', 'Acceptable use', 'Please by Friday', formatDate('2026-12-31'), 'Nothing to sign.']) expect(screen.getByText(t)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Read and accept' }));
    const d = within(await screen.findByRole('dialog', { name: 'Policy a' }));
    expect(d.getByText(/Lock your screen/)).toBeInTheDocument();
    expect(d.getByText(`Valid from ${formatDate('2026-12-01')}`)).toBeInTheDocument();
    await userEvent.click(d.getByRole('button', { name: 'Accept and sign' }));
    expect(await d.findByText('Read it first, then tick this.')).toBeInTheDocument();
    expect(d.getByText('Type your name to sign.')).toBeInTheDocument();
    await userEvent.click(d.getByRole('checkbox'));
    await userEvent.type(d.getByLabelText(/Your full name/), 'Asha Rao');
    await userEvent.click(d.getByRole('button', { name: 'Accept and sign' }));
    expect(await d.findByText('The wording changed a moment ago. Read it again')).toBeInTheDocument();
    const done = { ...waits, waits: false, acceptedAt: '2026-12-19T09:00:00.000Z', signedName: 'Asha Rao' };
    api.set(`POST ${P}/a/accept`, text(done));
    api.set(`GET ${P}/a`, text(done));
    api.set(`GET ${P}`, { policies: [done], papers: [] });
    await userEvent.click(d.getByRole('button', { name: 'Accept and sign' }));
    expect(await d.findByText(`You accepted it on ${formatDateTime(done.acceptedAt)} as Asha Rao.`)).toBeInTheDocument();
    expect(api.to(`POST ${P}/a/accept`)[1]!.body).toEqual({ contentHash: 'h1', signedName: 'Asha Rao' });
    await userEvent.click(d.getByRole('button', { name: 'Close' }));
    await discardTyped();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByText('Accepted')).toBeInTheDocument();
    expect(screen.queryByText(/waits for you/)).not.toBeInTheDocument();
  });

  it('asks again after a change, and shows one that need not be accepted', async () => {
    const changed = policy('a', { waits: true, changed: true });
    const free = policy('b', { category: null, effectiveDate: null });
    const old = policy('c', { acceptedAt: '2026-11-02T09:00:00.000Z' });
    mockApi({
      [`GET ${P}`]: { policies: [changed, policy('d', { waits: true }), free, old], papers: [] },
      [`GET ${P}/a`]: text(changed, '<p>Rich <strong>words</strong></p>'), [`GET ${P}/b`]: text(free), [`GET ${P}/c`]: text(old),
    });
    const { unmount } = page('/o/acme/policies?policy=a');
    const d = within(await screen.findByRole('dialog'));
    expect(await d.findByText('The wording changed since you accepted it.')).toBeInTheDocument();
    expect(d.getByText('words').tagName).toBe('STRONG');
    expect(screen.getByText('2 policies wait for you. Read it, then accept it with your name.')).toBeInTheDocument();
    expect(screen.getByText('Changed, accept again')).toBeInTheDocument();
    unmount();
    page('/o/acme/policies?policy=c');
    expect(await screen.findByText(`You accepted it on ${formatDateTime('2026-11-02T09:00:00.000Z')}.`)).toBeInTheDocument();
  });

  it('lists the papers to sign', async () => {
    mockApi({ [`GET ${P}`]: { policies: [], papers: [paper('a', { message: 'Your new contract', answerBy: '2026-12-24' }), paper('b', { kind: 'document', status: 'signed', closedAt: '2026-12-05T08:00:00.000Z' })] } });
    page();
    expect(await screen.findByText('No policies yet.')).toBeInTheDocument();
    for (const t of ['To sign', 'Contract', 'Your new contract', formatDate('2026-12-24'), 'Signed', 'Document', formatDate('2026-12-05T08:00:00.000Z')]) expect(screen.getByText(t)).toBeInTheDocument();
    expect(screen.getAllByText('Sign it with your personal link in the email from Legal.')).toHaveLength(1);
    expect(screen.queryByRole('button', { name: /^Read/ })).not.toBeInTheDocument();
  });

  it('lists the papers to read, with nothing to sign', async () => {
    const mine = paper('a', { here: true, status: 'to-read' });
    mockApi({ [`GET ${P}`]: { policies: [], papers: [mine, paper('b', { status: 'to-read' })] }, [`GET ${ME}/papers/a`]: wording(mine) });
    page();
    expect(await screen.findByRole('heading', { name: 'Papers to read' })).toBeInTheDocument();
    expect(screen.getByText('Nothing to sign.')).toBeInTheDocument();
    expect(screen.getByText('Read it with your personal link in the email from Legal.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Read' }));
    const d = within(await screen.findByRole('dialog', { name: 'Paper a' }));
    expect(await d.findByText('You work from Monday.')).toBeInTheDocument();
    expect(d.queryByRole('button', { name: 'Sign' })).not.toBeInTheDocument();
  });

  it('signs a paper here and waits for Legal', async () => {
    const asked = paper('a', { here: true });
    const at = '2026-12-19T09:00:00.000Z';
    const sent = { ...asked, answer: { action: 'sign' as const, at, refused: null } };
    const api = mockApi({ [`GET ${P}`]: { policies: [], papers: [asked] }, [`GET ${ME}/papers/a`]: wording(asked), [`POST ${ME}/papers/a/sign`]: wording(sent) });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Read and sign' }));
    const d = within(await screen.findByRole('dialog', { name: 'Paper a' }));
    for (const t of ['CTR-000001', 'Acme Corp', 'You work from Monday.', 'Ravi Iyer, HR Head', `Signed on ${formatDate('2026-12-03T08:00:00.000Z')}`, 'Not yet']) expect(d.getByText(t)).toBeInTheDocument();
    expect(d.getByLabelText(/Your initials/)).toHaveValue('AR');
    await userEvent.click(d.getByRole('button', { name: 'Sign' }));
    for (const t of ['Read it first, then tick this.', 'Type your name to sign.', 'Say what you are here, such as your job title.']) expect(await d.findByText(t)).toBeInTheDocument();
    expect(api.to(`POST ${ME}/papers/a/sign`)).toHaveLength(0);

    await userEvent.click(d.getByRole('checkbox', { name: 'I have read this and agree to sign it electronically' }));
    await userEvent.type(d.getByLabelText(/Your full name/), 'Asha Rao');
    await userEvent.type(d.getByLabelText(/Your designation/), 'Engineer');
    api.set(`GET ${P}`, { policies: [], papers: [sent] });
    api.set(`GET ${ME}/papers/a`, wording(sent));
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await userEvent.setup({ advanceTimers: vi.advanceTimersByTime }).click(d.getByRole('button', { name: 'Sign' }));
    expect(await d.findByText(`You signed it on ${formatDateTime(at)}. Legal confirms it soon.`)).toBeInTheDocument();
    expect(api.to(`POST ${ME}/papers/a/sign`)[0]!.body).toEqual({ fingerprint: 'f1', signedName: 'Asha Rao', designation: 'Engineer', initials: 'AR', agree: true });
    expect(d.queryByRole('button', { name: 'Sign' })).not.toBeInTheDocument();

    const done = { ...asked, status: 'signed', closedAt: at };
    api.set(`GET ${P}`, { policies: [], papers: [done] });
    api.set(`GET ${ME}/papers/a`, wording(done));
    await act(() => vi.advanceTimersByTimeAsync(6000));
    await waitFor(() => expect(d.queryByText(/Legal confirms it soon/)).not.toBeInTheDocument());
    await userEvent.setup({ advanceTimers: vi.advanceTimersByTime }).click(d.getByRole('button', { name: 'Close' }));
    await discardTyped();
    expect(await screen.findByRole('button', { name: 'Read' })).toBeInTheDocument();
  });

  it('shows why Legal could not take an answer, and declines with a reason', async () => {
    const back = paper('a', { here: true, message: 'Please by Friday', answer: { action: 'sign', at: '2026-12-19T09:00:00.000Z', refused: 'The name is not yours' } });
    const declined = { ...back, answer: { action: 'decline' as const, at: '2026-12-19T09:10:00.000Z', refused: null } };
    const api = mockApi({ [`GET ${P}`]: { policies: [], papers: [back] }, [`GET ${ME}/papers/a`]: wording(back, { signerName: null, designation: 'Lead', signatures: [] }), [`POST ${ME}/papers/a/decline`]: wording(declined) });
    page('/o/acme/policies?paper=a');
    const d = within(await screen.findByRole('dialog', { name: 'Paper a' }));
    expect(await d.findByText('Legal could not take your answer: The name is not yours')).toBeInTheDocument();
    expect(d.getByLabelText(/Your designation/)).toHaveValue('Lead');
    expect(d.queryByText('Who signs it')).not.toBeInTheDocument();
    await userEvent.click(d.getByRole('button', { name: 'I do not want to sign it' }));
    await userEvent.click(d.getByRole('button', { name: 'Back to signing' }));
    await userEvent.click(d.getByRole('button', { name: 'I do not want to sign it' }));
    await userEvent.click(d.getByRole('button', { name: 'Decline to sign' }));
    expect(await d.findByText('Say why you do not sign it.')).toBeInTheDocument();
    await userEvent.type(d.getByLabelText(/Why you do not sign it/), 'The salary is wrong');
    api.set(`GET ${ME}/papers/a`, wording(declined));
    await userEvent.click(d.getByRole('button', { name: 'Decline to sign' }));
    expect(await d.findByText(`You declined it on ${formatDateTime(declined.answer.at)}. Legal confirms it soon.`)).toBeInTheDocument();
    expect(api.to(`POST ${ME}/papers/a/decline`)[0]!.body).toEqual({ reason: 'The salary is wrong' });
  });
});
