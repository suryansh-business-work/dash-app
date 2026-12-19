import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { DataGrant } from './api.ts';
import { DataAccess, grantLine } from './DataAccess.tsx';
import { API, member, show, toast } from './fixtures.ts';
import { when } from './format.ts';

const grant = (over: Partial<DataGrant> = {}): DataGrant => ({
  id: 'g1', email: 'max@acme.com', rights: ['people', 'new-right'], reason: 'Looks into sign-ups', by: 'olga@acme.com', at: '2026-12-01T10:00:00Z', endsAt: '2026-12-20T10:00:00Z', endedAt: null, endedBy: null, holds: true, ...over,
});
const GRANTS = `${API}/grants`;

describe('DataAccess', () => {
  it('says how long access lasts', () => {
    expect(grantLine(grant())).toBe(`Until ${when('2026-12-20T10:00:00Z')}`);
    expect(grantLine(grant({ holds: false }))).toBe(`Ended on ${when('2026-12-20T10:00:00Z')}`);
    expect(grantLine(grant({ holds: false, endedAt: '2026-12-02T10:00:00Z', endedBy: 'olga@acme.com' }))).toBe(`Ended by olga@acme.com on ${when('2026-12-02T10:00:00Z')}`);
  });

  it('gives access for some days', async () => {
    const api = mockApi({ [`GET ${GRANTS}`]: { grants: [], members: ['max@acme.com'] }, [`POST ${GRANTS}`]: { id: 'g1' } });
    show(<DataAccess title="Data access" />);
    expect(await screen.findByText('Nobody was given access yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Give access' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'Give access' }));
    await userEvent.click(dialog.getByRole('checkbox', { name: /Look at single people/ }));
    await userEvent.click(dialog.getByRole('button', { name: 'Give access' }));
    for (const text of ['Choose who', 'Choose what they may do', 'Choose when it ends', 'Say why']) expect(await screen.findByText(text)).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('combobox', { name: 'Member' }));
    await userEvent.click(screen.getByRole('option', { name: 'max@acme.com' }));
    await userEvent.click(dialog.getByRole('checkbox', { name: /Download events/ }));
    fireEvent.change(dialog.getByLabelText('Until'), { target: { value: '2027-01-02T09:00' } });
    await userEvent.type(dialog.getByRole('textbox', { name: 'Why' }), 'Monthly report');
    await userEvent.click(dialog.getByRole('button', { name: 'Give access' }));
    await toast('max@acme.com has access.');
    expect(api.to(`POST ${GRANTS}`)[0]!.body).toEqual({ email: 'max@acme.com', rights: ['export'], reason: 'Monthly report', endsAt: new Date('2027-01-02T09:00').toISOString() });
    expect(api.to(`GET ${GRANTS}`)).toHaveLength(2);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Give access' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('ends access before its time', async () => {
    const api = mockApi({ [`GET ${GRANTS}`]: { grants: [grant(), grant({ id: 'g2', email: 'ravi@acme.com', rights: ['export'], holds: false })], members: [] }, [`POST ${GRANTS}/g1/end`]: { ended: true } });
    show(<DataAccess title="Data access" />);
    expect(await screen.findByText('Look at single people, their visits and events, new-right')).toBeInTheDocument();
    expect(screen.getByText(/Everybody here is an owner or admin/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Give access' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'End the access of ravi@acme.com' })).not.toBeInTheDocument();
    const end = async (answer: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'End the access of max@acme.com' }));
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await end('Cancel');
    expect(api.to(`POST ${GRANTS}/g1/end`)).toHaveLength(0);
    await end('End access');
    await toast('Access ended.');
    api.set(`POST ${GRANTS}/g1/end`, { status: 404, body: { error: 'This access has ended already.' } });
    await end('End access');
    expect(await screen.findByText('This access has ended already.')).toBeInTheDocument();
  });

  it('has who opens the ready dashboards beside it', async () => {
    mockApi({ [`GET ${GRANTS}`]: { grants: [], members: [] }, [`GET ${API}/readers`]: { members: [], boards: [{ area: 'growth', label: 'Growth', who: 'usual', emails: [], portals: [] }] } });
    show(<DataAccess title="Data access" />);
    await userEvent.click(screen.getByRole('tab', { name: 'Ready dashboards' }));
    expect(await screen.findByRole('row', { name: /^Growth Everybody in Analytics/ })).toBeInTheDocument();
  });

  it('is for owners and admins', () => {
    mockApi({});
    show(<DataAccess title="Data access" />, member);
    expect(screen.getByText('Only owners and admins give access.')).toBeInTheDocument();
  });
});
