import type { PortalRecord, Session } from '@dashapp/platform-ui';
import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Route, Routes } from 'react-router-dom';
import { describe, expect, it } from 'vitest';
import type { Change, Person, PersonDetail } from './api.ts';
import { ADMIN, definition, M, member, owner } from './fixtures.ts';
import { Members } from './Members.tsx';

const change: Change = { id: 'c1', version: 1, createdAt: '2026-12-10T10:00:00Z', email: 'ravi@acme.com', action: 'suspend', status: 'waiting', reason: 'On leave', requestedBy: 'owner@acme.com' };
const asha: Person = {
  email: 'asha@acme.com', name: 'Asha Rao', role: 'member', status: 'active', jobTitle: 'Designer', photo: null, department: { id: 'd1', title: 'Design', deleted: false }, location: null,
  portals: ['crm', 'hr'], phone: '+91 98765 43210', roles: ['seller'], joinedOn: '2026-01-05', lastSeen: '2026-12-18T10:00:00Z', issues: [], waiting: null,
};
const ravi: Person = { ...asha, email: 'ravi@acme.com', name: '', jobTitle: null, department: null, portals: [], phone: null, roles: [], joinedOn: null, lastSeen: null, issues: ['no-name', 'odd'], waiting: change };
const boss: Person = { ...asha, email: 'owner@acme.com', name: 'Olga Owner', role: 'owner', portals: [], roles: [] };
const profile: PortalRecord = {
  ...record({ email: 'asha@acme.com', name: 'Asha Rao', phone: '+91 98765 43210', dateOfBirth: '1990-05-01', bio: 'Draws things', jobTitle: 'Designer', department: 'd1', manager: 'owner@acme.com', joinedOn: '2026-01-05' }, { id: 'p1', version: 4 }),
  refs: { department: { id: 'd1', title: 'Design', deleted: false } },
};
const can = { contact: true, work: true, access: true, why: null };
const detail = (over: Partial<PersonDetail> = {}): PersonDetail => ({ ...asha, full: true, profile, access: { crm: 'edit' }, changes: [], can, ...over });

const LIST = `GET ${ADMIN}/members`;
const ONE = `${ADMIN}/members/asha%40acme.com`;
const CHANGES = `POST ${ADMIN}/member-changes`;
const page = (session: Session = owner, path = '/o/acme/members') =>
  renderPage(<Routes><Route path="/o/:org/:section/*" element={<Members title="Members" />} /></Routes>, { definition, session, path });
const open = (session?: Session, tab = '') => page(session, `/o/acme/members/asha%40acme.com${tab}`);
const dialog = () => within(screen.getByRole('dialog'));
const press = (name: string) => userEvent.click(dialog().getByRole('button', { name }));
const pick = async (field: string, option: string) => {
  await userEvent.click(dialog().getByRole('combobox', { name: field }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

describe('Members list', () => {
  it('shows everyone with what they open, what is missing and what waits, and opens a person', async () => {
    mockApi({ [LIST]: { items: [asha, ravi, boss] }, [`GET ${ONE}`]: detail() });
    page();
    const line = await screen.findByRole('row', { name: 'Open ravi@acme.com' });
    for (const t of ['No portal', 'No name, odd', 'Suspend: waiting']) expect(within(line).getByText(t)).toBeInTheDocument();
    expect(within(screen.getByRole('row', { name: 'Open Olga Owner' })).getByText('Every portal')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('searchbox', { name: 'Search members' }), 'suspend');
    await waitFor(() => expect(screen.queryByRole('row', { name: 'Open Asha Rao' })).not.toBeInTheDocument());
    expect(screen.getByRole('row', { name: 'Open ravi@acme.com' })).toBeInTheDocument();
    await userEvent.clear(screen.getByRole('searchbox', { name: 'Search members' }));
    const own = await screen.findByRole('row', { name: 'Open Asha Rao' });
    expect(within(own).getByText('CRM, HR')).toBeInTheDocument();
    await userEvent.click(own);
    expect(await screen.findByRole('heading', { level: 1, name: 'Asha Rao' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Members' }));
    expect(await screen.findByRole('row', { name: 'Open Asha Rao' })).toBeInTheDocument();
  });

  it('shows what the latest email check says, and checks an address that nobody checked', async () => {
    const STATUSES = `GET ${ADMIN}/email-validations/statuses`;
    const CHECK = `POST ${ADMIN}/email-validations`;
    const api = mockApi({
      [LIST]: { items: [asha, ravi] }, [STATUSES]: { statuses: { 'asha@acme.com': { status: 'risky' }, 'ravi@acme.com': { status: 'odd' } } },
      [CHECK]: { status: 201, body: { record: { values: { status: 'verified' } }, checks: [] } },
    });
    page();
    const line = await screen.findByRole('row', { name: 'Open Asha Rao' });
    expect(await within(line).findByLabelText('Email Risky')).toBeInTheDocument();
    expect(api.to(STATUSES)[0].query.get('emails')).toBe('asha@acme.com,ravi@acme.com');
    expect(await screen.findByLabelText('Email Unknown')).toBeInTheDocument();
  });

  it('checks one address from its person page', async () => {
    const STATUSES = `GET ${ADMIN}/email-validations/statuses`;
    const CHECK = `POST ${ADMIN}/email-validations`;
    const api = mockApi({ [`GET ${ONE}`]: detail(), [STATUSES]: { statuses: {} }, [CHECK]: { status: 201, body: { record: { values: { status: 'verified' } }, checks: [] } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Check asha@acme.com' }));
    expect(await screen.findByLabelText('Email Verified')).toBeInTheDocument();
    expect(api.to(CHECK)[0].body).toEqual({ email: 'asha@acme.com' });
  });

  it('invites someone: checks the form, sends it and reads the list again', async () => {
    const api = mockApi({ [LIST]: { items: [asha] }, [CHANGES]: { status: 422, body: { error: 'Some fields need attention', fields: { email: 'This person is already a member.' } } } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Invite' }));
    await press('Send invitation');
    expect(await dialog().findByText('Enter an email address like name@example.com')).toBeInTheDocument();
    expect(dialog().getByText('Choose at least one portal')).toBeInTheDocument();
    expect(dialog().getByText('Say why, in a few words')).toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText('Email'), 'New@Acme.com');
    await userEvent.type(dialog().getByLabelText('Name (optional)'), 'New Person');
    await userEvent.type(dialog().getByLabelText('Reason'), 'Joins sales');
    await pick('Portals', 'CRM');
    await press('Send invitation');
    expect(await dialog().findByText('This person is already a member.')).toBeInTheDocument();
    api.set(CHANGES, { status: 201, body: record({}) });
    await press('Send invitation');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(CHANGES).at(-1)?.body).toEqual({ action: 'invite', email: 'new@acme.com', name: 'New Person', role: 'member', portals: ['crm'], reason: 'Joins sales' });
    expect(api.to(LIST)).toHaveLength(2);
  });

  it('only lets an owner make owners', async () => {
    mockApi({ [LIST]: { items: [] } });
    page(sessionAs('admin', 'admin', 'meera@acme.com'));
    expect(await screen.findByText('No members yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Invite' }));
    await userEvent.click(dialog().getByLabelText('Role'));
    expect(await screen.findByRole('option', { name: 'Admin' })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: 'Owner' })).not.toBeInTheDocument();
  });

  it('shows a plain member who works here, and lets them ask for portals', async () => {
    const api = mockApi({ [LIST]: { items: [{ email: asha.email, name: asha.name, role: 'member', status: 'active', jobTitle: null, photo: null, department: null, location: null }] }, [`POST ${ADMIN}/access-requests`]: record({}) });
    page(member);
    await screen.findByRole('row', { name: 'Open Asha Rao' });
    expect(screen.queryByText('Last seen')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask for portals' }));
    await press('Send request');
    expect(await dialog().findByText('Choose at least one portal')).toBeInTheDocument();
    await pick('Portals', 'Finance');
    await userEvent.type(dialog().getByLabelText('Reason'), 'Month end');
    await press('Send request');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${ADMIN}/access-requests`)[0]?.body).toEqual({ portals: ['finance'], reason: 'Month end' });
  });

  it('shows a failed list', async () => {
    mockApi({ [LIST]: { status: 500, body: { error: 'Members are down' } } });
    page();
    expect(await screen.findByText('Members are down')).toBeInTheDocument();
  });
});

describe('One member', () => {
  it('shows the details, the access and the history', async () => {
    const asked = [{ ...change, status: 'refused', response: 'Not now' }, { ...change, id: 'c2', status: 'parked' }];
    mockApi({
      [`GET ${ONE}`]: detail({ changes: asked, photo: { id: 'f9', name: 'me.png', mime: 'image/png', size: 9 } }),
      [`GET ${ONE}/history`]: {
        items: [
          {
            id: 'h1', at: '2026-12-11T10:00:00Z', action: 'access', step: 'done', by: 'owner@acme.com', reason: 'New team',
            changes: [{ field: 'role', before: 'guest', after: 'admin' }, { field: 'portals', before: 'crm, legacy', after: null }, { field: 'phone', before: null, after: '99' }, { field: 'address', private: true }, { field: 'odd', after: 'x' }],
          },
        ],
      },
    });
    open();
    for (const t of ['Draws things', '+91 98765 43210', 'Designer · Design']) expect(await screen.findByText(t)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Access' }));
    expect(screen.getByText('seller')).toBeInTheDocument();
    expect(screen.getByText('Edit')).toBeInTheDocument();
    expect(screen.getByText('On leave · Not now')).toBeInTheDocument();
    expect(screen.getByText('parked')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'History' }));
    for (const t of ['Role: guest → Admin', 'Portals: CRM, legacy → empty', 'Phone: empty → 99', 'Address changed (private)', 'odd: empty → x', 'New team']) {
      expect(await screen.findByText(t)).toBeInTheDocument();
    }
  });

  it('asks for other access, without portals for an admin', async () => {
    const api = mockApi({ [`GET ${ONE}`]: detail(), [CHANGES]: record({}) });
    open(undefined, '?selectedtab=access');
    await userEvent.click(await screen.findByRole('button', { name: 'Change access' }));
    await pick('Role', 'Admin');
    expect(dialog().queryByRole('combobox', { name: 'Portals' })).not.toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText('Reason'), 'Leads the team');
    await press('Ask for this change');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(CHANGES)[0]?.body).toEqual({ action: 'access', email: 'asha@acme.com', name: '', role: 'admin', portals: [], reason: 'Leads the team' });
    expect(api.to(`GET ${ONE}`)).toHaveLength(2);
  });

  it('suspends with a reason, and shows a refusal of the server', async () => {
    const api = mockApi({ [`GET ${ONE}`]: detail(), [CHANGES]: { status: 409, body: { error: 'An organization needs an owner.' } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Remove' }));
    await press('Cancel');
    await userEvent.click(screen.getByRole('button', { name: 'Suspend' }));
    await press('Suspend member');
    expect(await dialog().findByText('Say why, in a few words')).toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText('Reason'), 'On leave');
    await press('Suspend member');
    expect(await dialog().findByText('An organization needs an owner.')).toBeInTheDocument();
    expect(api.to(CHANGES)[0]?.body).toEqual({ action: 'suspend', email: 'asha@acme.com', reason: 'On leave' });
  });

  it('takes back a change that waits, and offers no other change meanwhile', async () => {
    const api = mockApi({ [`GET ${ONE}`]: detail({ issues: ['no-phone'], waiting: change }), [`POST ${ADMIN}/member-changes/c1/cancel`]: record({}) });
    open();
    expect(await screen.findByText('Needs attention: No phone')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Suspend' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Take it back' }));
    await userEvent.type(dialog().getByLabelText('Reason'), 'Asked by mistake');
    await press('Take it back');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${ADMIN}/member-changes/c1/cancel`)[0]?.body).toEqual({ reason: 'Asked by mistake' });
  });

  it('restores a suspended person', async () => {
    mockApi({ [`GET ${ONE}`]: detail({ status: 'suspended', role: '', profile: null, roles: [], jobTitle: null, department: null, lastSeen: null, joinedOn: null }), [`GET ${ONE}/history`]: { items: [] } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Restore' }));
    expect(dialog().getByText('They get back the role and the portals they had before.')).toBeInTheDocument();
    await press('Cancel');
    expect(screen.getByText('Opened before')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Suspend' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Access' }));
    expect(screen.getByText('No custom roles.')).toBeInTheDocument();
    expect(screen.getByText('Nobody asked for a change yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'History' }));
    expect(await screen.findByText('Nothing changed yet.')).toBeInTheDocument();
  });

  it('gives custom roles', async () => {
    const api = mockApi({
      [`GET ${ONE}`]: detail(),
      [`GET ${M}/roles`]: { items: [record({ key: 'seller', name: 'Seller' }), record({ key: 'buyer', name: 'Buyer' }, { id: 'r2' }), record({ key: 'old', name: 'Old', status: 'archived' }, { id: 'r3' })] },
      [`PUT ${ONE}/roles`]: { status: 422, body: { error: 'Some fields need attention', fields: { roles: 'There is no role "buyer".' } } },
    });
    open(undefined, '?selectedtab=access');
    await userEvent.click(await screen.findByRole('button', { name: 'Change custom roles' }));
    expect(await dialog().findByText('Seller')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('combobox', { name: 'Custom roles' }));
    expect(screen.queryByRole('option', { name: 'Old' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: 'Buyer' }));
    await userEvent.type(dialog().getByLabelText('Reason'), 'Buys too');
    await press('Save');
    expect(await dialog().findByText('There is no role "buyer".')).toBeInTheDocument();
    api.set(`PUT ${ONE}/roles`, record({}));
    await press('Save');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${ONE}/roles`)[1]?.body).toEqual({ roles: ['seller', 'buyer'], reason: 'Buys too' });
  });

  it('limits an admin to places, and lifts the limit', async () => {
    const adminProfile = { ...profile, values: { ...profile.values, placeScope: ['l1', 'gone'] } };
    const api = mockApi({
      [`GET ${ONE}`]: detail({ role: 'admin', profile: adminProfile }),
      [`GET ${M}/locations`]: { items: [record({ name: 'Pune store' }, { id: 'l1' }), record({ name: 'Goa store' }, { id: 'l2' })] },
      [`PUT ${ONE}/places`]: record({}),
    });
    open(undefined, '?selectedtab=access');
    expect(await screen.findByText(/^Limited to Pune store, A place that is gone/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Change places' }));
    expect(await dialog().findByText('Pune store')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('combobox', { name: 'Places' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Goa store' }));
    await userEvent.type(dialog().getByLabelText('Reason'), 'Moves to Goa');
    await press('Save');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${ONE}/places`)[0]?.body).toEqual({ places: ['l1', 'gone', 'l2'], reason: 'Moves to Goa' });
  });

  it('shows that an admin is not limited, and gives only owners the button', async () => {
    mockApi({ [`GET ${ONE}`]: detail({ role: 'admin' }), [`GET ${M}/locations`]: { status: 500, body: { error: 'Places are down' } } });
    const { unmount } = open(undefined, '?selectedtab=access');
    expect(await screen.findByText(/^Not limited/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Change places' }));
    expect(await dialog().findByText('Places are down')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    unmount();
    open(sessionAs('admin', 'admin', 'boss@acme.com'), '?selectedtab=access');
    expect(await screen.findByText(/^Not limited/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Change places' })).not.toBeInTheDocument();
  });

  it('says when the custom roles cannot be read', async () => {
    mockApi({ [`GET ${ONE}`]: detail(), [`GET ${M}/roles`]: { status: 500, body: { error: 'Roles are down' } } });
    open(undefined, '?selectedtab=access');
    await userEvent.click(await screen.findByRole('button', { name: 'Change custom roles' }));
    expect(await dialog().findByText('Roles are down')).toBeInTheDocument();
  });

  it('shows the health of the account', async () => {
    mockApi({ [`GET ${ONE}`]: detail(), [`GET ${ONE}/health`]: { email: 'asha@acme.com', base: 100, sum: 0, score: 100, band: 'good', items: [] } });
    open();
    await userEvent.click(await screen.findByRole('tab', { name: 'Health' }));
    expect(await screen.findByText('Everyone starts with 100 points.')).toBeInTheDocument();
  });

  it('shows what the person paid', async () => {
    mockApi({ [`GET ${ONE}`]: detail(), [`GET ${ONE}/payments`]: { currency: 'INR', paid: { count: 0, total: 0 }, refunded: { count: 0, total: 0 }, kept: 0, items: [], total: 0 } });
    open();
    await userEvent.click(await screen.findByRole('tab', { name: 'Payments' }));
    expect(await screen.findByText('No payments yet.')).toBeInTheDocument();
  });

  it('shows the days a person was here', async () => {
    mockApi({ [`GET ${ONE}`]: detail(), [`GET ${ONE}/activity`]: { from: '2025-12-20', to: '2026-12-19', days: [] } });
    open();
    await userEvent.click(await screen.findByRole('tab', { name: 'Activity' }));
    expect(await screen.findByText('Not here in the last year.')).toBeInTheDocument();
  });

  it('edits the details with the work part, and clears the manager', async () => {
    const api = mockApi({
      [`GET ${ONE}`]: detail(),
      'GET /api/o/acme/staff': { items: [{ email: 'owner@acme.com', name: 'Olga Owner', role: 'owner' }, { email: 'meera@acme.com', name: 'Meera', role: 'admin' }] },
      [`PUT ${ONE}/profile`]: profile,
    });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit details' }));
    const phone = dialog().getByLabelText('Phone (optional)');
    await userEvent.clear(phone);
    await userEvent.type(phone, 'abc');
    await press('Save');
    expect(await dialog().findByText(/^Enter a valid phone number/)).toBeInTheDocument();
    await userEvent.clear(phone);
    const manager = dialog().getByRole('combobox', { name: 'Manager (optional)' });
    await userEvent.click(manager);
    await userEvent.click(await screen.findByRole('option', { name: /Meera/ }));
    await userEvent.type(dialog().getByLabelText('Reason (optional)'), 'Left the number');
    await press('Save');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${ONE}/profile`)[0]?.body).toMatchObject({ version: 4, reason: 'Left the number', values: { name: 'Asha Rao', phone: null, photo: null, jobTitle: 'Designer', department: 'd1', manager: 'meera@acme.com' } });

    await userEvent.click(screen.getByRole('button', { name: 'Edit details' }));
    const again = dialog().getByRole('combobox', { name: 'Manager (optional)' });
    await userEvent.clear(again);
    await press('Save');
    await waitFor(() => expect(api.to(`PUT ${ONE}/profile`)).toHaveLength(2));
    expect(api.to(`PUT ${ONE}/profile`)[1]?.body).toMatchObject({ values: { manager: null } });
  });

  it('lets a plain member change only their contact details, and see no access buttons', async () => {
    const api = mockApi({ [`GET ${ONE}`]: detail({ profile: null, can: { contact: true, work: false, access: false, why: 'Only organization owners and admins can do this.' } }), [`PUT ${ONE}/profile`]: profile });
    open(member);
    await userEvent.click(await screen.findByRole('button', { name: 'Edit details' }));
    expect(screen.queryByRole('button', { name: /Suspend/ })).not.toBeInTheDocument();
    expect(dialog().queryByLabelText('Job title (optional)')).not.toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText('City (optional)'), 'Pune');
    await press('Save');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const body = api.to(`PUT ${ONE}/profile`)[0]?.body as { values: Record<string, unknown> };
    expect(body.values).toMatchObject({ name: 'Asha Rao', city: 'Pune' });
    expect(body.values).not.toHaveProperty('manager');
    await userEvent.click(screen.getByRole('tab', { name: 'Access' }));
    expect(screen.queryByText('Changes of access')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Change custom roles' })).not.toBeInTheDocument();
  });

  it('shows the badges of the person', async () => {
    const badge = { id: 'g1', title: 'Star', description: null, image: null, condition: 'manual' };
    const api = mockApi({ [`GET ${ONE}`]: detail(), [`GET ${ADMIN}/badge-awards/progress`]: { items: [{ badge, held: false, revoked: false, award: null, has: null, needs: null }] } });
    open(undefined, '?selectedtab=badges');
    expect(await screen.findByRole('group', { name: 'Star' })).toBeInTheDocument();
    expect(api.to(`GET ${ADMIN}/badge-awards/progress`)[0]?.query.get('email')).toBe('asha@acme.com');
  });

  it('gives a person their own tabs: codes, addresses and data, and nobody else', async () => {
    mockApi({ [`GET ${ONE}`]: detail(), [`GET ${ONE}/code-channels`]: { email: 'asha@acme.com', channels: [], check: null }, [`GET ${ONE}/addresses`]: { items: [], most: 20 } });
    const first = open(owner);
    await screen.findByRole('tab', { name: 'Health' });
    expect(screen.queryByRole('tab', { name: 'Sign-in codes' })).not.toBeInTheDocument();
    first.unmount();
    open(member, '?selectedtab=codes');
    expect(await screen.findByText('Where your sign-in codes go')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Addresses' }));
    expect(await screen.findByText('You have no addresses yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'My data' }));
    expect(await screen.findByRole('button', { name: 'Download my data' })).toBeInTheDocument();
  });

  it('says why an admin cannot touch an owner', async () => {
    mockApi({ [`GET ${ONE}`]: detail({ role: 'owner', can: { contact: false, work: false, access: false, why: 'Only an owner can change an owner.' } }) });
    open(sessionAs('admin', 'admin', 'meera@acme.com'));
    expect(await screen.findByLabelText('Remove: Only an owner can change an owner.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Edit details' })).not.toBeInTheDocument();
  });

  it('shows only the short card of a colleague, a missing person and a failed history', async () => {
    const { full: _, ...short } = detail({ jobTitle: null, department: null });
    mockApi({ [`GET ${ONE}`]: { ...short, full: false } });
    const first = open(member);
    expect(await screen.findByText('asha@acme.com')).toBeInTheDocument();
    expect(screen.queryByRole('tab')).not.toBeInTheDocument();
    first.unmount();
    mockApi({ [`GET ${ONE}`]: { status: 404, body: { error: 'This person is not in the organization.' } } });
    const second = open();
    expect(await screen.findByText('This person is not in the organization.')).toBeInTheDocument();
    second.unmount();
    mockApi({ [`GET ${ONE}`]: detail(), [`GET ${ONE}/history`]: { status: 500, body: { error: 'History is down' } } });
    open(undefined, '?selectedtab=history');
    expect(await screen.findByText('History is down')).toBeInTheDocument();
  });
});
