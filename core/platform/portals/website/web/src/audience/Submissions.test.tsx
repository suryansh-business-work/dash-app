import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { admin, API, M, page, R } from '../fixtures.ts';
import { Submissions } from './Submissions.tsx';

vi.setConfig({ testTimeout: 30_000 });

const demo = record({
  name: 'Kiran', email: 'kiran@globex.com', company: 'Globex', formType: 'demo', subject: 'Demo please', message: 'We have 40 people.', status: 'new',
  attachments: [{ id: 'f9', name: 'brief.pdf', mime: 'application/pdf', size: 5 }], pageUrl: 'https://acme.com/pricing',
}, { id: 's1', version: 2 });
const spam = record({ name: 'Bot', email: 'bot@spam.io', formType: 'contact', status: 'spam' }, { id: 's2' });
const HELD = (id: string) => `GET ${API}/submissions/${id}/held`;
const LINKS = (id: string) => `GET ${API}/submissions/${id}/links`;
const one = (rec: typeof demo) => ({ [LINKS(rec.id)]: { items: [] }, [`GET ${M('submissions')}`]: page([rec]), [`GET ${R('submissions', rec.id)}`]: rec, [HELD(rec.id)]: { files: [], canOpen: true } });
const open = (path = '/o/acme') => renderPage(<Submissions title="Contact submissions" />, { ...admin, path });
const choose = async (box: HTMLElement, option: string) => {
  await userEvent.click(box);
  await userEvent.click(screen.getByRole('option', { name: option }));
};

describe('Contact submissions', () => {
  it('lists what visitors sent, newest first', async () => {
    const api = mockApi({ [`GET ${M('submissions')}`]: page([demo, spam]) });
    open();
    const row = (await screen.findByText('kiran@globex.com')).closest('tr')!;
    expect(within(row).getByText('Demo request')).toBeInTheDocument();
    expect(within(row).getByText('Demo please')).toBeInTheDocument();
    expect(screen.getByText('Spam')).toBeInTheDocument();
    expect(api.to(`GET ${M('submissions')}`)[0]!.query.get('sort')).toBe('createdAt');
  });

  it('filters by form and by status', async () => {
    const api = mockApi({ [`GET ${M('submissions')}`]: page([]) });
    open();
    expect(await screen.findByText('No submissions yet.')).toBeInTheDocument();
    await choose(screen.getByRole('combobox', { name: 'Form' }), 'Quote request');
    expect(await screen.findByText('Nothing matches these filters.')).toBeInTheDocument();
    await choose(screen.getByRole('combobox', { name: 'Status' }), 'Spam');
    await vi.waitFor(() => expect(api.to(`GET ${M('submissions')}`).at(-1)!.query.get('f.status')).toBe('spam'));
    expect(api.to(`GET ${M('submissions')}`).at(-1)!.query.get('f.formType')).toBe('quote');
  });

  it('opens a submission with attachments, gives it to a colleague and resolves it with a note', async () => {
    const api = mockApi({
      ...one(demo), [`PUT ${API}/submissions/s1`]: demo,
      [`GET ${API}/staff`]: { items: [{ email: 'ravi@acme.com', name: 'Ravi', role: 'member' }], total: 1 },
    });
    open('/o/acme?submission=s1');
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('We have 40 people.')).toBeInTheDocument();
    expect(within(dialog).getByRole('link', { name: 'brief.pdf' })).toHaveAttribute('href', '/api/o/acme/files/f9');
    expect(within(dialog).getByRole('link', { name: 'Reply by email' })).toHaveAttribute('href', 'mailto:kiran@globex.com?subject=Re%3A%20Demo%20please');
    expect(within(dialog).getByRole('button', { name: 'Save' })).toBeDisabled();
    await choose(within(dialog).getByRole('combobox', { name: 'Status' }), 'Resolved');
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Who answers it' }));
    await userEvent.click(await screen.findByRole('option', { name: /Ravi/ }));
    fireEvent.change(within(dialog).getByLabelText('Note'), { target: { value: ' Sent the deck ' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(api.to(`PUT ${API}/submissions/s1`)).toHaveLength(1));
    expect(api.to(`PUT ${API}/submissions/s1`)[0]!.body).toEqual({ values: { status: 'resolved', assignee: 'ravi@acme.com', note: 'Sent the deck' }, version: 2 });
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('takes the colleague off and shows what the server refused', async () => {
    const given = { ...demo, values: { ...demo.values, assignee: 'ravi@acme.com' } };
    const api = mockApi({
      ...one(given), [`GET ${API}/staff`]: { items: [{ email: 'ravi@acme.com', name: 'Ravi', role: 'member' }], total: 1 },
      [`PUT ${API}/submissions/s1`]: { status: 422, body: { error: 'Check the form', fields: { assignee: 'Choose a colleague who can open Website.' } } },
    });
    open('/o/acme?submission=s1');
    const dialog = await screen.findByRole('dialog');
    const who = await within(dialog).findByRole('combobox', { name: 'Who answers it' });
    await vi.waitFor(() => expect(who).toHaveValue('Ravi'));
    await userEvent.hover(who);
    await userEvent.click(within(dialog).getByLabelText('Clear'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Choose a colleague who can open Website.')).toBeInTheDocument();
    expect((api.to(`PUT ${API}/submissions/s1`)[0]!.body as { values: Record<string, unknown> }).values.assignee).toBeNull();
  });

  it('deletes a submission after asking', async () => {
    const api = mockApi({ ...one(demo), [`DELETE ${API}/submissions/s1`]: { status: 204 } });
    open('/o/acme?submission=s1');
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    let ask = (await screen.findByText('Delete this submission?')).closest('[role="dialog"]') as HTMLElement;
    await userEvent.click(within(ask).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${API}/submissions/s1`)).toHaveLength(0);
    await vi.waitFor(() => expect(screen.queryByText('Delete this submission?')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    ask = (await screen.findByText('Delete this submission?')).closest('[role="dialog"]') as HTMLElement;
    await userEvent.click(within(ask).getByRole('button', { name: 'Delete' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${API}/submissions/s1`)[0]!.query.get('version')).toBe('2');
  });

  it.each([
    ['support', 'https://support.dashapp.cloud/o/acme/tickets?ticket=t1', 'Lead: Kiran'],
    ['crm', 'https://crm.dashapp.cloud/o/acme/leads/l1', 'Ticket: Demo please'],
  ])('leads to what %s made from it, and only names what another portal made', async (portal, href, plain) => {
    const items = [{ kind: 'support.tickets', id: 't1', title: 'Demo please', state: 'waiting-on-customer' }, { kind: 'crm.leads', id: 'l1', title: 'Kiran', state: 'new' }];
    mockApi({ ...one(demo), [LINKS('s1')]: { items } });
    const { session } = admin;
    const apps = ['support', 'crm'].map((id) => ({ ...session.apps[0]!, id, url: `https://${id}.dashapp.cloud/` }));
    const orgs = [{ ...session.orgs[0]!, portals: ['website', portal] }];
    renderPage(<Submissions title="Contact submissions" />, { ...admin, session: { ...session, apps, orgs }, path: '/o/acme?submission=s1' });
    const part = within(await screen.findByRole('region', { name: 'What became of it' }));
    expect(part.getByRole('link')).toHaveAttribute('href', href);
    expect(part.getByText('waiting on customer')).toBeInTheDocument();
    expect(part.getByText(plain)).not.toHaveAttribute('href');
  });

  it('lists files that were held back, which admins download or delete', async () => {
    const files = [
      { id: 'h1', name: 'run.exe', size: 300, reason: 'Not an image, a PDF or an office file', deletedOn: '2026-12-30T00:00:00Z' },
      { id: 'h2', name: 'big.zip', size: 3_145_728, reason: 'Not an image, a PDF or an office file', deletedOn: '2026-12-30T00:00:00Z' },
    ];
    const api = mockApi({ ...one(demo), [HELD('s1')]: { files, canOpen: true }, [`DELETE ${API}/held/h1`]: { ok: true } });
    open('/o/acme?submission=s1');
    const part = await screen.findByRole('region', { name: 'Files held back' });
    expect(within(part).getByText(/run\.exe \(1 KB\)/)).toHaveTextContent('Deleted on 30 Dec 2026.');
    expect(within(part).getByText(/big\.zip \(3\.0 MB\)/)).toBeInTheDocument();
    expect(within(part).getByRole('link', { name: 'Download run.exe' })).toHaveAttribute('href', `${API}/held/h1?submission=s1`);
    const ask = async (answer: string) => {
      await userEvent.click(await within(part).findByRole('button', { name: 'Delete run.exe' }));
      const box = (await screen.findByText('Delete run.exe?')).closest('[role="dialog"]') as HTMLElement;
      await userEvent.click(within(box).getByRole('button', { name: answer }));
      await vi.waitFor(() => expect(screen.queryByText('Delete run.exe?')).not.toBeInTheDocument());
    };
    await ask('Cancel');
    expect(api.to(`DELETE ${API}/held/h1`)).toHaveLength(0);
    api.set(HELD('s1'), { files: [], canOpen: true });
    await ask('Delete');
    await vi.waitFor(() => expect(screen.queryByText('Files held back')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${API}/held/h1`)[0]!.query.get('submission')).toBe('s1');
  });

  it('only tells a member about files held back', async () => {
    const files = [{ id: 'h1', name: 'run.exe', size: 300, reason: 'Not known', deletedOn: '2026-12-30T00:00:00Z' }];
    mockApi({ ...one(demo), [HELD('s1')]: { files, canOpen: false } });
    open('/o/acme?submission=s1');
    expect(await screen.findByText(/Only an owner or admin can download them/)).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Download run.exe' })).not.toBeInTheDocument();
  });

  it('shows the error when the list or one submission cannot load', async () => {
    mockApi({ [`GET ${M('submissions')}`]: { status: 500, body: { error: 'Submissions are unavailable' } }, [`GET ${R('submissions', 's9')}`]: { status: 404, body: { error: 'Not found' } } });
    open('/o/acme?submission=s9');
    expect(await screen.findByText('Submissions are unavailable')).toBeInTheDocument();
    expect(await within(screen.getByRole('dialog')).findByText('Not found')).toBeInTheDocument();
  });

  it('opens a bare submission from its row, fills the gaps and closes', async () => {
    const bare = record({ name: 'Lee', email: 'lee@mail.com', formType: 'survey', status: 'odd' }, { id: 's3' });
    const api = mockApi(one(bare));
    open();
    expect(await screen.findByText('odd')).toBeInTheDocument();
    await userEvent.click(screen.getByText('Lee'));
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('survey from Lee')).toBeInTheDocument();
    expect(within(dialog).getAllByText('—')).toHaveLength(3);
    expect(within(dialog).getByText('No message.')).toBeInTheDocument();
    expect(within(dialog).queryByText('Attachments')).not.toBeInTheDocument();
    expect(within(dialog).getByRole('link', { name: 'Reply by email' })).toHaveAttribute('href', 'mailto:lee@mail.com?subject=Re%3A%20your%20message');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.calls.filter((c) => c.method !== 'GET')).toHaveLength(0);
  });
});
