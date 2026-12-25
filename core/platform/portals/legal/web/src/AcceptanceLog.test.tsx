import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { AcceptanceDetailDialog, AcceptanceForm, AcceptanceLog } from './AcceptanceLog.tsx';
import type { AcceptanceDetail } from './api.ts';
import { acceptance, definition, LEGAL, M, member, page, privacy } from './fixtures.ts';

const terms = record({ title: 'Terms of Service', status: 'published', category: 'terms', content: 'Be nice.' }, { id: 'p2' });
const wording = (versionNo: number, isCurrent: boolean, contentHash: string, content: string) =>
  ({ id: `w${versionNo}`, versionNo, title: 'Privacy Policy', slug: 'privacy-policy', content, contentHash, editedBy: 'nisha@acme.com', createdAt: '2026-10-01T10:00:00Z', isCurrent });
const detail = (over: Partial<AcceptanceDetail> = {}): AcceptanceDetail => ({
  acceptance,
  policy: privacy,
  acceptedVersion: wording(1, false, 'abc123', 'We keep a lot.'),
  isCurrent: false,
  stillCounts: false,
  policyHistory: [wording(1, false, 'abc123', 'We keep a lot.'), wording(2, true, 'def456', 'We keep little.')],
  personAcceptances: [acceptance],
  outstanding: [privacy],
  sameWordingCount: 0,
  sameWording: [],
  ...over,
});

describe('Acceptance log', () => {
  it('lists who accepted what', async () => {
    mockApi({ [`GET ${M}/acceptances`]: page([acceptance]) });
    renderPage(<AcceptanceLog title="Acceptance log" />, { definition, session: member });
    expect(await screen.findByText('a@x.com')).toBeInTheDocument();
  });

  it('says when nobody has accepted anything', async () => {
    mockApi({ [`GET ${M}/acceptances`]: page([]) });
    renderPage(<AcceptanceLog title="Acceptance log" />, { definition, session: member });
    expect(await screen.findByText('Nobody has accepted a policy yet.')).toBeInTheDocument();
  });

  it('records an acceptance of published policies', async () => {
    const onSaved = vi.fn();
    const api = mockApi({ [`GET ${M}/policies`]: page([privacy, terms]), [`POST ${LEGAL}/acceptances`]: { items: [acceptance] } });
    renderPage(<AcceptanceForm onClose={() => {}} onSaved={onSaved} />, { definition, session: member });
    const dialog = screen.getByRole('dialog');
    await waitFor(() => expect(api.to(`GET ${M}/policies`)[0]?.query.get('f.status')).toBe('published'));
    await userEvent.type(within(dialog).getByLabelText('Email'), 'bad');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    expect(await within(dialog).findByText('Enter a valid email address')).toBeInTheDocument();
    expect(within(dialog).getByText('Select at least one policy to accept')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Email'));
    await userEvent.type(within(dialog).getByLabelText('Email'), 'a@x.com');
    await userEvent.click(within(dialog).getByLabelText('Policies'));
    await userEvent.click(await screen.findByRole('option', { name: 'Terms of Service' }));
    await userEvent.keyboard('{Escape}');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(`POST ${LEGAL}/acceptances`)[0]?.body).toMatchObject({ email: 'a@x.com', policyIds: ['p2'], method: 'manual', surface: 'portal' });
  });

  it('records a consent only with the name it was signed with', async () => {
    const api = mockApi({ [`GET ${M}/policies`]: page([]) });
    renderPage(<AcceptanceForm consent onClose={() => {}} onSaved={() => {}} />, { definition, session: member });
    const dialog = screen.getByRole('dialog');
    await waitFor(() => expect(api.to(`GET ${M}/policies`)[0]?.query.get('f.category')).toBe('consent'));
    expect(await within(dialog).findByText('Nothing is published yet.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    expect(await within(dialog).findByText('Type the name the consent is signed with')).toBeInTheDocument();
  });

  it('shows the accepted wording against the current one and what is still owed', async () => {
    mockApi({ [`GET ${LEGAL}/acceptances/a1/detail`]: detail() });
    renderPage(<AcceptanceDetailDialog acceptance={acceptance} onClose={() => {}} />, { definition, session: member });
    expect(await screen.findByText('Accepted version 1; the policy has changed since.')).toBeInTheDocument();
    expect(screen.getByText('We keep a lot.')).toBeInTheDocument();
    expect(screen.getByText(/Version 2 \(current\)/)).toBeInTheDocument();
    expect(screen.getByText('Still to accept').parentElement?.parentElement).toHaveTextContent('Privacy Policy');
  });

  it('says that an earlier wording still counts after a small correction', async () => {
    mockApi({ [`GET ${LEGAL}/acceptances/a1/detail`]: detail({ stillCounts: true }) });
    renderPage(<AcceptanceDetailDialog acceptance={acceptance} onClose={() => {}} />, { definition, session: member });
    expect(await screen.findByText('Accepted version 1. It still counts: only small corrections followed.')).toBeInTheDocument();
  });

  it('says when the current wording was accepted and nothing is owed', async () => {
    mockApi({ [`GET ${LEGAL}/acceptances/a1/detail`]: detail({ acceptedVersion: wording(2, true, 'abc123', 'We keep little.'), isCurrent: true, outstanding: [] }) });
    renderPage(<AcceptanceDetailDialog acceptance={acceptance} onClose={() => {}} />, { definition, session: member });
    expect(await screen.findByText('Accepted the current wording (version 2).')).toBeInTheDocument();
    expect(screen.getByText('Nothing: every published policy is accepted in its current wording.')).toBeInTheDocument();
  });

  it('names others who accepted the same wording, and says when the account is gone', async () => {
    const gone = record({ ...acceptance.values, accountDeletedAt: '2026-11-01T09:00:00Z' }, { id: 'a1' });
    const other = record({ email: 'b@x.com', name: 'Bina', acceptedAt: '2026-10-02T09:00:00Z' }, { id: 'a2' });
    const api = mockApi({ [`GET ${LEGAL}/acceptances/a1/detail`]: detail() });
    const first = renderPage(<AcceptanceDetailDialog acceptance={acceptance} onClose={() => {}} />, { definition, session: member });
    expect(await screen.findByText('Nobody else has accepted this wording.')).toBeInTheDocument();
    expect(screen.queryByText(/deleted their account/)).not.toBeInTheDocument();
    first.unmount();
    api.set(`GET ${LEGAL}/acceptances/a1/detail`, detail({ acceptance: gone, sameWording: [other], sameWordingCount: 60 }));
    renderPage(<AcceptanceDetailDialog acceptance={gone} onClose={() => {}} />, { definition, session: member });
    expect(await screen.findByText('Others who accepted this wording (60)')).toBeInTheDocument();
    expect(screen.getByText(/^Bina · b@x.com · /)).toBeInTheDocument();
    expect(screen.getByText('The latest 1 are shown.')).toBeInTheDocument();
    expect(screen.getByText(/This person deleted their account on/)).toBeInTheDocument();
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${LEGAL}/acceptances/a1/detail`]: { status: 404, body: { error: 'Acceptance not found' } } });
    renderPage(<AcceptanceDetailDialog acceptance={acceptance} onClose={() => {}} />, { definition, session: member });
    expect(await screen.findByText('Acceptance not found')).toBeInTheDocument();
  });
});

describe('Acceptance log, more', () => {
  it('opens an entry and records an acceptance from the log, or cancels it', async () => {
    const api = mockApi({
      [`GET ${M}/acceptances`]: page([acceptance]),
      [`GET ${LEGAL}/acceptances/a1/detail`]: detail(),
      [`GET ${M}/policies`]: page([privacy]),
      [`POST ${LEGAL}/acceptances`]: { items: [acceptance] },
    });
    renderPage(<AcceptanceLog title="Acceptance log" />, { definition, session: member });
    await userEvent.click(await screen.findByText('a@x.com'));
    expect(await screen.findByText('Accepted version 1; the policy has changed since.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Record acceptance' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Record acceptance' }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Email'), { target: { value: 'b@x.com' } });
    await waitFor(() => expect(api.to(`GET ${M}/policies`)).toHaveLength(2));
    // Browser autofill hands the select a plain string.
    await waitFor(() => expect(dialog.querySelector('.MuiSelect-nativeInput')).not.toBeNull());
    fireEvent.change(dialog.querySelector('.MuiSelect-nativeInput')!, { target: { value: 'p1' } });
    await userEvent.click(within(dialog).getByText('Portal'));
    await userEvent.click(await screen.findByText('Website', { selector: 'li' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${LEGAL}/acceptances`)[0]?.body).toMatchObject({ email: 'b@x.com', policyIds: ['p1'], surface: 'website' });
    await waitFor(() => expect(api.to(`GET ${M}/acceptances`).length).toBeGreaterThan(1));
  });

  it('asks for the signed name once the method is a consent form, and shows a failed policy list', async () => {
    mockApi({ [`GET ${M}/policies`]: { status: 500, body: { error: 'Policies are down' } } });
    renderPage(<AcceptanceForm onClose={() => {}} onSaved={() => {}} />, { definition, session: member });
    const dialog = screen.getByRole('dialog');
    expect(await within(dialog).findByText('Policies are down')).toBeInTheDocument();
    expect(within(dialog).queryByLabelText('Signed as')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByText('Recorded by staff'));
    await userEvent.click(await screen.findByText('Consent form', { selector: 'li' }));
    expect(within(dialog).getByText('The name the consent was signed with.')).toBeInTheDocument();
  });

  it('shows a deleted policy and a bare entry with dashes', async () => {
    const bare = record({ email: 'z@x.com' }, { id: 'a1' });
    mockApi({ [`GET ${LEGAL}/acceptances/a1/detail`]: detail({ acceptance: bare, policy: null, acceptedVersion: null, policyHistory: [], personAcceptances: [bare], outstanding: [] }) });
    renderPage(<AcceptanceDetailDialog acceptance={bare} onClose={() => {}} />, { definition, session: member });
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    expect(await screen.findByText('This policy has been deleted.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'z@x.com · Policy' })).toBeInTheDocument();
    expect(screen.queryByText('Policy history')).not.toBeInTheDocument();
    expect(screen.getAllByText('—').length).toBeGreaterThanOrEqual(7);
    expect(screen.getByText('Everything z@x.com accepted').parentElement?.parentElement).toHaveTextContent('Policy');
  });

  it('says when the accepted wording is no longer kept, and marks an author-less wording', async () => {
    const noAuthor = { ...wording(3, true, 'zzz', ''), editedBy: '' };
    mockApi({ [`GET ${LEGAL}/acceptances/a1/detail`]: detail({ acceptedVersion: null, policyHistory: [noAuthor] }) });
    renderPage(<AcceptanceDetailDialog acceptance={acceptance} onClose={() => {}} />, { definition, session: member });
    expect(await screen.findByText('The wording that was accepted is no longer kept.')).toBeInTheDocument();
    expect(screen.getByText(/Version 3 \(current\) · .* · —/)).toBeInTheDocument();
  });

  it('shows an accepted wording with no text as a dash', async () => {
    mockApi({ [`GET ${LEGAL}/acceptances/a1/detail`]: detail({ acceptedVersion: wording(1, true, 'abc123', ''), isCurrent: true, policyHistory: [] }) });
    renderPage(<AcceptanceDetailDialog acceptance={acceptance} onClose={() => {}} />, { definition, session: member });
    expect(await screen.findByText('Accepted wording (version 1)')).toBeInTheDocument();
    expect(screen.getByText('Accepted wording (version 1)').parentElement?.parentElement).toHaveTextContent('—');
  });
});
