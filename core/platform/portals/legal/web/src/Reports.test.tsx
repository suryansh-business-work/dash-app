import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import type { PortalRecord } from '@dashapp/platform-ui';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ReportDetail } from './api.ts';
import { definition, LEGAL, M, member, owner, page } from './fixtures.ts';
import { ReportDialog, Reports } from './Reports.tsx';

const REPORTS = `${LEGAL}/reports`;
const DETAIL = `GET ${REPORTS}/r1/detail`;
const report = (more: Record<string, unknown> = {}): PortalRecord => record({
  title: 'Buy now', reportNo: 'RPT-000001', contentKind: 'post', contentId: 'p1', contentUrl: 'https://acme.com/p/1', contentText: 'Buy now, very cheap', reason: 'spam',
  reporterName: 'Ravi', reporterEmail: 'ravi@x.com', ownerName: 'Olga', ownerEmail: 'olga@x.com', raisedVia: 'app', status: 'received', ...more,
}, { id: 'r1', version: 1 });
const detail = (more: Partial<ReportDetail> = {}): ReportDetail => ({ report: report(), history: [], sameCount: 0, same: [], ownerTakenDown: 0, ...more });
const top = () => within(screen.getAllByRole('dialog').at(-1)!);
const press = (name: string) => userEvent.click(top().getByRole('button', { name }));
const type = (label: string, value: string) => fireEvent.change(top().getByLabelText(label), { target: { value } });
const show = (session = owner, onChanged = vi.fn()) => {
  renderPage(<ReportDialog id="r1" title="Buy now" onClose={() => {}} onChanged={onChanged} />, { definition, session });
  return onChanged;
};

describe('Reported content', () => {
  it('logs a report that reached the team, and opens it', async () => {
    const api = mockApi({ [`GET ${M}/reports`]: page([]), [`POST ${REPORTS}`]: { status: 422, body: { error: 'Check the fields', fields: { details: 'Tell us more about it' } } }, [DETAIL]: detail() });
    renderPage(<Reports title="Reported content" />, { definition, session: member });
    expect(await screen.findByText('Nobody reported anything yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Report content' }));
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Report content' }));
    type('Their email', 'x');
    await press('Report');
    expect(await screen.findByText('Say which content it is about')).toBeInTheDocument();
    expect(screen.getByText('Pick a reason')).toBeInTheDocument();
    expect(screen.getByText('Enter a valid email address')).toBeInTheDocument();
    type('Their email', 'olga@x.com');
    type('Address of the content', 'https://acme.com/p/1');
    await userEvent.click(top().getByRole('combobox', { name: 'Kind' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Comment' }));
    await userEvent.click(top().getByRole('combobox', { name: 'Reason' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Something else' }));
    await press('Report');
    expect(await screen.findByText('Tell us more about it')).toBeInTheDocument();
    api.set(`POST ${REPORTS}`, report());
    type('What is wrong with it', 'It is rude');
    await press('Report');
    expect(await screen.findByText('Buy now, very cheap')).toBeInTheDocument();
    expect(api.to(`POST ${REPORTS}`)[1]?.body).toMatchObject({ contentKind: 'comment', contentUrl: 'https://acme.com/p/1', reason: 'other', details: 'It is rude', ownerEmail: 'olga@x.com' });
    await press('Close');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  }, 30_000);

  it('opens the report the address names, and says when there is none', async () => {
    mockApi({ [`GET ${M}/reports`]: page([report()]), [`GET ${M}/reports/r9`]: { status: 404, body: { error: 'Report not found' } } });
    renderPage(<Reports title="Reported content" />, { definition, session: member, path: '/o/acme?open=r9' });
    expect(await screen.findByText('Report not found')).toBeInTheDocument();
  });

  it('shows the content, who else reported it, the owner’s record and what happened', async () => {
    const at = '2026-12-01T09:00:00Z';
    mockApi({
      [DETAIL]: detail({
        report: report({ contentImage: 'https://acme.com/p/1.jpg', status: 'taken-down', decidedBy: 'boss@acme.com', decidedAt: at, note: 'Clear spam', details: 'Third time' }),
        sameCount: 3, ownerTakenDown: 2,
        same: [{ id: 'r2', reportNo: 'RPT-000002', reason: 'fraud', details: '', reporterName: 'Sara', status: 'taken-down', createdAt: at }],
        history: [{ at, by: 'nisha@acme.com', action: 'in-review', note: '' }, { at, by: 'boss@acme.com', action: 'taken-down', note: 'Clear spam' }, { at, by: 'x', action: 'merged', note: '' }],
      }),
    });
    show(member);
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    expect(await screen.findByText('4 reports about it')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'What was reported' })).toHaveAttribute('src', 'https://acme.com/p/1.jpg');
    expect(screen.getByRole('link', { name: 'https://acme.com/p/1' })).toBeInTheDocument();
    expect(screen.getByText('RPT-000002 · Sara · Fraud or scam · Taken down')).toBeInTheDocument();
    expect(screen.getByText('And 2 more.')).toBeInTheDocument();
    expect(screen.getByText('Content of this owner that is taken down: 2.')).toBeInTheDocument();
    expect(screen.getByText(/^Taken down · boss@acme.com · .*: Clear spam$/)).toBeInTheDocument();
    expect(screen.getByText(/^Review started · nisha@acme.com/)).toBeInTheDocument();
    expect(screen.getByText(/^merged · x/)).toBeInTheDocument();
    expect(screen.getByText(/Only owners and admins take content down/)).toBeInTheDocument();
    for (const name of ['Change verdict', 'Email the owner', 'Email the reporter']) expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
  });

  it('shows a report that only has an id, and one that could not be loaded', async () => {
    const bare = report({ contentUrl: null, contentText: null, ownerName: null, ownerEmail: null, reporterName: null, reporterEmail: null, status: 'dismissed', decidedBy: 'boss@acme.com', decidedAt: '2026-12-01T09:00:00Z' });
    const api = mockApi({ [DETAIL]: detail({ report: bare }) });
    show();
    expect(await screen.findByText('Only its id is known: p1')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Email the reporter' })).not.toBeInTheDocument();
    expect(screen.getByText(/^Looks fine · boss@acme.com · [^:]*:?[^:]*$/)).toBeInTheDocument();
    await press('Change verdict');
    expect(top().getByRole('radio', { name: 'Take it down' })).toBeChecked();
    expect(top().getByRole('radio', { name: /Keep it/ })).toBeDisabled();
    expect(top().queryByLabelText('Email the owner')).not.toBeInTheDocument();
    api.set(DETAIL, { status: 500, body: { error: 'Reports are down' } });
    renderPage(<ReportDialog id="r1" title="Again" onClose={() => {}} onChanged={() => {}} />, { definition, session: owner });
    expect(await screen.findByText('Reports are down')).toBeInTheDocument();
  });
});

describe('Working on a report', () => {
  it('takes it into review, puts it back, and adds notes to a decided one', async () => {
    const REVIEW = `POST ${REPORTS}/r1/review`;
    const api = mockApi({ [DETAIL]: detail(), [REVIEW]: report() });
    const onChanged = show(member);
    await userEvent.click(await screen.findByRole('button', { name: 'Review' }));
    await userEvent.click(top().getByLabelText('I am looking at it'));
    await press('Save');
    expect(await screen.findByText('Write a note')).toBeInTheDocument();
    await userEvent.click(top().getByLabelText('I am looking at it'));
    api.set(DETAIL, detail({ report: report({ status: 'in-review' }) }));
    await press('Save');
    expect(await screen.findByText('Written down.')).toBeInTheDocument();
    expect(onChanged).toHaveBeenCalledOnce();
    expect(api.to(REVIEW)[0]?.body).toEqual({ note: '', looking: true });
    await userEvent.click(await screen.findByRole('button', { name: 'Note or put back' }));
    await userEvent.click(top().getByLabelText('Put it back in the queue'));
    api.set(DETAIL, detail({ report: report({ status: 'dismissed' }) }));
    await press('Save');
    await waitFor(() => expect(api.to(REVIEW)[1]?.body).toEqual({ note: '', looking: false }));
    await userEvent.click(await screen.findByRole('button', { name: 'Add a note' }));
    expect(top().queryByRole('switch')).not.toBeInTheDocument();
    type('Note', 'Asked the editor');
    await press('Save');
    await waitFor(() => expect(api.to(REVIEW)[2]?.body).toEqual({ note: 'Asked the editor', looking: null }));
  }, 30_000);

  it('takes content down for every report, and brings it back', async () => {
    const VERDICT = `POST ${REPORTS}/r1/verdict`;
    const down = report({ status: 'taken-down' });
    const api = mockApi({ [DETAIL]: detail(), [VERDICT]: { report: down, closed: 3 } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Decide' }));
    await press('Keep it');
    expect(await screen.findByText('Choose to take it down or to keep it')).toBeInTheDocument();
    expect(top().queryByLabelText('Email the owner')).not.toBeInTheDocument();
    await userEvent.click(top().getByRole('radio', { name: 'Take it down' }));
    await userEvent.click(top().getByLabelText('Email the people who reported it'));
    type('Why (for the team)', 'Clear spam');
    type('Message in those emails (optional)', 'No adverts');
    expect(top().getByLabelText('Email the owner')).toBeChecked();
    api.set(DETAIL, detail({ report: down }));
    await press('Take it down');
    expect(await screen.findByText('Decided. It answers 3 reports.')).toBeInTheDocument();
    expect(api.to(VERDICT)[0]?.body).toEqual({ verdict: 'take-down', note: 'Clear spam', message: 'No adverts', tellReporters: false, tellOwner: true });
    await userEvent.click(await screen.findByRole('button', { name: 'Change verdict' }));
    expect(top().getByRole('radio', { name: /Keep it/ })).toBeChecked();
    await userEvent.click(top().getByLabelText('Email the owner'));
    api.set(VERDICT, { report: report({ status: 'dismissed' }), closed: 1 });
    await press('Keep it');
    expect(await screen.findByText('Decided.', undefined, { timeout: 10_000 })).toBeInTheDocument();
    expect(api.to(VERDICT)[1]?.body).toMatchObject({ verdict: 'keep', tellReporters: true, tellOwner: false });
  }, 30_000);

  it('writes to the reporter or the owner', async () => {
    const MAIL = `POST ${REPORTS}/r1/mail`;
    const api = mockApi({ [DETAIL]: detail(), [MAIL]: report() });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Email the reporter' }));
    expect(top().getByText('To ravi@x.com. The number of the report is added.')).toBeInTheDocument();
    await press('Send');
    expect(await screen.findByText('Write a subject')).toBeInTheDocument();
    await press('Cancel');
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await press('Email the owner');
    expect(top().getByText('To olga@x.com. They are not told who reported it.')).toBeInTheDocument();
    type('Subject', 'About your post');
    type('Message', 'Please change it');
    await press('Send');
    expect(await screen.findByText('The email is on its way.')).toBeInTheDocument();
    expect(api.to(MAIL)[0]?.body).toEqual({ to: 'owner', subject: 'About your post', message: 'Please change it' });
    for (const name of ['Review', 'Decide']) {
      await press(name);
      await press('Cancel');
      await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    }
  }, 30_000);
});
