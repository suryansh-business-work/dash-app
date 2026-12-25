import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { definition, LEGAL, M, member, owner, page, privacy, unasked } from './fixtures.ts';
import { Consents, Policies, PolicyForm } from './Policies.tsx';
import { slugify } from './schemas.ts';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), RichTextEditor: (await import('./testkit.tsx')).PlainEditor }));

const list = (session = member) => renderPage(<Policies title="Policies" />, { definition, session });
const form = (session = owner, onSaved = vi.fn()) => {
  renderPage(<PolicyForm policy={privacy} consent={false} onClose={() => {}} onSaved={onSaved} />, { definition, session });
  return onSaved;
};
const history = {
  items: [
    { id: 'p1', versionNo: 2, title: 'Privacy Policy', slug: 'privacy-policy', content: 'We keep little.', contentHash: 'b'.repeat(64), editedBy: 'nisha@acme.com', approvedBy: 'chief@acme.com', createdAt: '2026-11-02T10:00:00Z', isCurrent: true },
    { id: 'v1', versionNo: 1, title: 'Privacy Policy', slug: 'privacy-policy', content: 'We keep a lot.', contentHash: 'a'.repeat(64), editedBy: 'boss@acme.com', createdAt: '2026-10-01T10:00:00Z', isCurrent: false },
  ],
};

describe('Policies', () => {
  it('makes a slug from a title', () => {
    expect(slugify('Privacy Policy!')).toBe('privacy-policy');
    expect(slugify('  Terms & Conditions 2026 ')).toBe('terms-conditions-2026');
  });

  it('creates a policy with a slug made from its title', async () => {
    const api = mockApi({ [`GET ${M}/policies`]: page([]), [`POST ${LEGAL}/policies`]: privacy });
    list();
    expect(await screen.findByText('No policies yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New policy' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create policy' }));
    expect(await within(dialog).findByText('Title is required')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Cookie Policy');
    expect(within(dialog).getByLabelText('Slug')).toHaveValue('cookie-policy');
    fireEvent.change(within(dialog).getByLabelText('Content'), { target: { value: '<p>We use cookies.</p>' } });
    await userEvent.type(within(dialog).getByLabelText('Type'), 'Cookie notice');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create policy' }));
    await waitFor(() => expect(api.to(`POST ${LEGAL}/policies`)).toHaveLength(1));
    expect(api.to(`POST ${LEGAL}/policies`)[0]?.body).toMatchObject({
      title: 'Cookie Policy', slug: 'cookie-policy', category: 'other', status: 'draft', requiresAcceptance: true, sortOrder: 0, policyType: 'Cookie notice', content: '<p>We use cookies.</p>', notify: false,
    });
  });

  it('says who will see a policy and saves the choice', async () => {
    const api = mockApi({ [`PUT ${LEGAL}/policies/p1`]: { policy: privacy, notified: 0 } });
    const onSaved = form();
    expect(screen.getByText('It is on the public pages and in your apps once it is published.')).toBeInTheDocument();
    await userEvent.click(screen.getByText('Everyone'));
    await userEvent.click(await screen.findByText('HR only', { selector: 'li' }));
    expect(screen.getByText('Nobody sees it outside this portal, except who is asked to accept it.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(`PUT ${LEGAL}/policies/p1`)[0]?.body).toMatchObject({ audience: 'hr' });
  });

  it('shows the server’s slug clash under the slug', async () => {
    mockApi({
      [`GET ${M}/policies`]: page([]),
      [`POST ${LEGAL}/policies`]: { status: 422, body: { error: 'Check the highlighted fields', fields: { slug: 'A policy with this slug already exists' } } },
    });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New policy' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Privacy Policy');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create policy' }));
    expect(await within(dialog).findByText('A policy with this slug already exists')).toBeInTheDocument();
  });

  it('offers to tell everyone who accepted when an owner rewords a published policy', async () => {
    const api = mockApi({
      [`GET ${LEGAL}/policies/p1/reach`]: { count: 2, alreadyNotified: false, lastNotifiedAt: null, lastNotifiedCount: null },
      [`PUT ${LEGAL}/policies/p1`]: { policy: privacy, notified: 2 },
    });
    const onSaved = form();
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).queryByText(/accepted this policy/)).not.toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Content'), { target: { value: '<p>We keep even less now.</p>' } });
    expect(await within(dialog).findByText('2 people have accepted this policy.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByLabelText('Tell everyone who accepted this policy about the change'));
    await userEvent.type(within(dialog).getByLabelText('What changed'), 'Shorter retention');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(`PUT ${LEGAL}/policies/p1`)[0]?.body).toMatchObject({ content: '<p>We keep even less now.</p>', notify: true, notifySummary: 'Shorter retention', version: 3 });
  });

  it('lets an owner say that a new wording is only a small correction', async () => {
    const api = mockApi({
      [`GET ${LEGAL}/policies/p1/reach`]: { count: 2, alreadyNotified: false, lastNotifiedAt: null, lastNotifiedCount: null },
      [`PUT ${LEGAL}/policies/p1`]: { policy: privacy, notified: 0 },
    });
    const onSaved = form();
    fireEvent.change(screen.getByLabelText('Content'), { target: { value: 'We keep little' } });
    expect(screen.getByText(/Whoever accepted the wording before is not asked again/)).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('People must accept it'));
    expect(screen.getByText(/The wording stays approved as it was/)).toBeInTheDocument();
    await userEvent.click(await screen.findByLabelText('Tell everyone who accepted this policy about the change'));
    await userEvent.click(screen.getByLabelText('Only a small correction'));
    expect(screen.queryByLabelText('Tell everyone who accepted this policy about the change')).not.toBeInTheDocument();
    await userEvent.type(screen.getByLabelText("Owner's email"), 'asha@acme.com');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(`PUT ${LEGAL}/policies/p1`)[0]?.body).toMatchObject({ smallFix: true, notify: false, ownerEmail: 'asha@acme.com', classification: '' });
  });

  it('says who approved the wording, and does not call an unchanged one a correction', async () => {
    const approved = record({ ...privacy.values, approvedBy: 'boss@acme.com', approvedAt: '2026-11-02T10:00:00Z', classification: 'internal' }, { id: 'p1', version: 3 });
    const api = mockApi({ [`PUT ${LEGAL}/policies/p1`]: { policy: approved, notified: 0 } });
    const onSaved = vi.fn();
    renderPage(<PolicyForm policy={approved} consent={false} onClose={() => {}} onSaved={onSaved} />, { definition, session: owner });
    expect(screen.getByText(/Approved by boss@acme.com on/)).toBeInTheDocument();
    expect(screen.queryByLabelText('Only a small correction')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(`PUT ${LEGAL}/policies/p1`)[0]?.body).toMatchObject({ smallFix: false, classification: 'internal' });
  });

  it('does not offer the notice to a member', async () => {
    mockApi({});
    form(member);
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Content'), { target: { value: '<p>More.</p>' } });
    expect(within(dialog).queryByText(/Tell everyone/)).not.toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: 'Send change notice' })).not.toBeInTheDocument();
  });

  it('lists every wording, newest first', async () => {
    mockApi({ [`GET ${LEGAL}/policies/p1/versions`]: history });
    form();
    await userEvent.click(screen.getByRole('button', { name: 'Version history (2)' }));
    const dialog = screen.getAllByRole('dialog').at(-1)!;
    expect(await within(dialog).findByText(/Version 2 \(current\)/)).toBeInTheDocument();
    expect(within(dialog).getByText(/approved by chief@acme.com/)).toBeInTheDocument();
    expect(within(dialog).getByText('We keep a lot.')).toBeInTheDocument();
    expect(within(dialog).getByText(/boss@acme.com/)).toBeInTheDocument();
  });

  it('sends a change notice after confirming', async () => {
    const api = mockApi({
      [`GET ${LEGAL}/policies/p1/reach`]: { count: 1, alreadyNotified: false, lastNotifiedAt: null, lastNotifiedCount: null },
      [`POST ${LEGAL}/policies/p1/notify`]: { policy: privacy, notified: 1 },
    });
    form();
    await userEvent.click(screen.getByRole('button', { name: 'Send change notice' }));
    const confirm = screen.getAllByRole('dialog').at(-1)!;
    expect(await within(confirm).findByText(/goes to the 1 person who accepted it/)).toBeInTheDocument();
    await userEvent.type(within(confirm).getByLabelText('What changed'), 'Typo fixes');
    await userEvent.click(within(confirm).getByRole('button', { name: 'Send notice' }));
    expect(await screen.findByText('Change notice queued for 1 person.')).toBeInTheDocument();
    expect(api.to(`POST ${LEGAL}/policies/p1/notify`)[0]?.body).toEqual({ summary: 'Typo fixes' });
  });
});

describe('Consents', () => {
  it('lists only consent forms and checks their wording', async () => {
    const api = mockApi({ [`GET ${M}/policies`]: page([]), [`POST ${LEGAL}/policies`]: record({ ...privacy.values, category: 'consent' }, { id: 'p2' }) });
    renderPage(<Consents title="Consents" />, { definition, session: member });
    await screen.findByText('No consent forms yet.');
    expect(api.to(`GET ${M}/policies`)[0]?.query.get('f.category')).toBe('consent');
    await userEvent.click(screen.getByRole('button', { name: 'New consent form' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Photo consent');
    fireEvent.change(within(dialog).getByLabelText('Consent text'), { target: { value: '<p><strong>Too short</strong></p>' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create consent form' }));
    expect(await within(dialog).findByText('Consent text must be at least 20 characters')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Consent text'), { target: { value: '<p>Too short, but now it is long enough.</p>' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create consent form' }));
    await waitFor(() => expect(api.to(`POST ${LEGAL}/policies`)).toHaveLength(1));
    expect(api.to(`POST ${LEGAL}/policies`)[0]?.body).toMatchObject({ category: 'consent', slug: 'photo-consent' });
  });
});

describe('Policies, more', () => {
  it('opens a listed policy, saves it and closes another', async () => {
    const terms = record({ ...privacy.values, title: 'Terms', policyNo: 'POL-000002', slug: 'terms', status: 'draft' }, { id: 'p2', version: 1 });
    const api = mockApi({ [`GET ${M}/policies`]: page([privacy, terms]), [`PUT ${LEGAL}/policies/p2`]: { policy: terms, notified: 0 } });
    list();
    await userEvent.click(await screen.findByText('Terms'));
    let dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Edit policy')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByText('Terms'));
    dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${LEGAL}/policies/p2`)[0]?.body).toMatchObject({ slug: 'terms', version: 1, notify: false });
    await waitFor(() => expect(api.to(`GET ${M}/policies`).length).toBeGreaterThan(1));
  });

  it('records a consent from the consents page, or cancels it', async () => {
    const consentForm = record({ title: 'Photo consent', status: 'published', category: 'consent' }, { id: 'p3' });
    const api = mockApi({ [`GET ${M}/policies`]: page([consentForm]), [`POST ${LEGAL}/acceptances`]: { items: [] } });
    renderPage(<Consents title="Consents" />, { definition, session: member });
    expect(await screen.findByText('The wording people agree to when they give consent. Each consent is recorded with the exact wording and the name it was signed with.')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'Record consent' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Record consent' }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Email'), { target: { value: 'a@x.com' } });
    fireEvent.change(within(dialog).getByLabelText('Signed as'), { target: { value: 'Asha' } });
    await userEvent.click(within(dialog).getByLabelText('Consent forms'));
    await userEvent.click(await screen.findByText('Photo consent', { selector: 'li' }));
    await userEvent.keyboard('{Escape}');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${LEGAL}/acceptances`)[0]?.body).toMatchObject({ method: 'consent', signedName: 'Asha', policyIds: ['p3'] });
  });

  it('fills in a sparse policy and changes its category, status, slug and acceptance', async () => {
    const sparse = record({ title: 'Old', policyNo: 'POL-000009', requiresAcceptance: false, content: 'x' }, { id: 'p9', version: 7, updatedBy: 'boss@acme.com' });
    const api = mockApi({ [`PUT ${LEGAL}/policies/p9`]: { policy: sparse, notified: 0 } });
    const onSaved = vi.fn();
    renderPage(<PolicyForm policy={sparse} consent={false} onClose={() => {}} onSaved={onSaved} />, { definition, session: owner });
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('POL-000009 · last edited by boss@acme.com')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Version history (1)' })).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Order')).toHaveValue(0);
    expect(within(dialog).getByLabelText('People must accept it')).not.toBeChecked();
    fireEvent.change(within(dialog).getByLabelText('Title'), { target: { value: 'New title' } });
    expect(within(dialog).getByLabelText('Slug')).toHaveValue('');
    fireEvent.change(within(dialog).getByLabelText('Slug'), { target: { value: 'old' } });
    fireEvent.change(within(dialog).getByLabelText('Order'), { target: { value: '' } });
    await userEvent.click(within(dialog).getByText('Other'));
    await userEvent.click(await screen.findByText('Security', { selector: 'li' }));
    await userEvent.click(within(dialog).getByText('Draft'));
    await userEvent.click(await screen.findByText('Retired', { selector: 'li' }));
    await userEvent.click(within(dialog).getByLabelText('People must accept it'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(`PUT ${LEGAL}/policies/p9`)[0]?.body).toMatchObject({
      title: 'New title', slug: 'old', category: 'security', status: 'retired', requiresAcceptance: true, sortOrder: 0, version: 7,
    });
  });

  it('counts who accepted while loading, says when one person did, and cannot notify nobody', async () => {
    let answer = { count: 1, alreadyNotified: false, lastNotifiedAt: null, lastNotifiedCount: null };
    mockApi({ [`GET ${LEGAL}/policies/p1/reach`]: () => answer });
    const { unmount } = renderPage(<PolicyForm policy={privacy} consent={false} onClose={() => {}} onSaved={() => {}} />, { definition, session: owner });
    fireEvent.change(within(screen.getByRole('dialog')).getByLabelText('Content'), { target: { value: 'Changed.' } });
    expect(screen.getByText('Counting who accepted it…')).toBeInTheDocument();
    expect(await screen.findByText('1 person has accepted this policy.')).toBeInTheDocument();
    unmount();
    answer = { ...answer, count: 0 };
    renderPage(<PolicyForm policy={privacy} consent={false} onClose={() => {}} onSaved={() => {}} />, { definition, session: owner });
    fireEvent.change(within(screen.getByRole('dialog')).getByLabelText('Content'), { target: { value: 'Changed.' } });
    expect(await screen.findByText('0 people have accepted this policy.')).toBeInTheDocument();
    expect(screen.getByLabelText('Tell everyone who accepted this policy about the change')).toBeDisabled();
  });

  it('shows who was asked to accept, links the PDF and deletes after a warning', async () => {
    const api = mockApi({ [`GET ${LEGAL}/policies/p1/signing`]: unasked, [`POST ${LEGAL}/policies/p1/ask`]: { asked: 1, skipped: 0, record: privacy }, [`DELETE ${LEGAL}/delete/policies/p1`]: { status: 204 } });
    const onSaved = form();
    expect(screen.getByRole('link', { name: 'PDF' })).toHaveAttribute('href', `${LEGAL}/policies/p1/pdf`);
    expect(screen.getByRole('link', { name: 'Word' })).toHaveAttribute('href', `${LEGAL}/policies/p1/word`);
    await userEvent.click(screen.getByRole('button', { name: 'Asked to accept' }));
    expect(await screen.findByText('Nobody was asked by email yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask people' }));
    fireEvent.change(screen.getByLabelText('Email addresses'), { target: { value: 'a@x.com' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Asked 1 person.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Send' })).not.toBeInTheDocument());
    await userEvent.click(within(screen.getAllByRole('dialog').at(-1)!).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Asked to accept' }));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(screen.getAllByRole('dialog').at(-1)!).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(screen.getAllByRole('dialog').at(-1)!).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(`DELETE ${LEGAL}/delete/policies/p1`)[0]?.query.get('version')).toBe('3');
  });

  it('shows a history that failed, is empty, or has a wording with no author or text', async () => {
    const bare = { id: 'w1', versionNo: 1, title: 'Privacy Policy', slug: 'privacy-policy', content: '', contentHash: 'c'.repeat(64), editedBy: '', createdAt: '2026-10-01T10:00:00Z', isCurrent: false };
    const api = mockApi({ [`GET ${LEGAL}/policies/p1/versions`]: { status: 500, body: { error: 'History is down' } } });
    form();
    await userEvent.click(screen.getByRole('button', { name: 'Version history (2)' }));
    expect(await screen.findByText('History is down')).toBeInTheDocument();
    api.set(`GET ${LEGAL}/policies/p1/versions`, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('No versions yet.')).toBeInTheDocument();
    await userEvent.click(within(screen.getAllByRole('dialog').at(-1)!).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    api.set(`GET ${LEGAL}/policies/p1/versions`, { items: [bare] });
    await userEvent.click(screen.getByRole('button', { name: 'Version history (2)' }));
    expect(await screen.findByText(/Version 1 · .* · unknown author/)).toBeInTheDocument();
    expect(screen.getByText('—')).toBeInTheDocument();
  });

  it('says when everyone was already told, counts several people, and can be cancelled', async () => {
    const api = mockApi({
      [`GET ${LEGAL}/policies/p1/reach`]: { count: 3, alreadyNotified: true, lastNotifiedAt: '2026-11-01T10:00:00Z', lastNotifiedCount: 3 },
      [`POST ${LEGAL}/policies/p1/notify`]: { policy: privacy, notified: 3 },
    });
    form();
    await userEvent.click(screen.getByRole('button', { name: 'Send change notice' }));
    let confirm = screen.getAllByRole('dialog').at(-1)!;
    expect(await within(confirm).findByText('Everyone who accepted this policy has already been told about this wording.')).toBeInTheDocument();
    await userEvent.click(within(confirm).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    api.set(`GET ${LEGAL}/policies/p1/reach`, { count: 3, alreadyNotified: false, lastNotifiedAt: null, lastNotifiedCount: null });
    await userEvent.click(screen.getByRole('button', { name: 'Send change notice' }));
    confirm = screen.getAllByRole('dialog').at(-1)!;
    expect(await within(confirm).findByText(/goes to the 3 people who accepted it/)).toBeInTheDocument();
    await userEvent.click(within(confirm).getByRole('button', { name: 'Send notice' }));
    expect(await screen.findByText('Change notice queued for 3 people.')).toBeInTheDocument();
  });
});
