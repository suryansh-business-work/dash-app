import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import { KnownPeopleBox, knownLabel } from './KnownPeople.tsx';
import { known, person } from './meetingsFixtures.ts';
import type { KnownPeople } from './meetingsApi.ts';

const PEOPLE = `${CRM}/leads/l1/people`;
const FIND = `GET ${CRM}/people`;
const SAME = `PUT ${PEOPLE}`;
const member1 = person({ key: 'admin.membership-subscribers:s1', kind: 'member', label: 'Member', name: 'Asha R', email: '', phone: '', via: 'phone' });

const show = (routes: Record<string, unknown>, value: KnownPeople | undefined) => {
  const api = mockApi(routes);
  const changed: string[] = [];
  renderPage(<KnownPeopleBox leadId="l1" known={value} onChanged={() => changed.push('x')} />, { session: member, definition });
  return { api, changed };
};

describe('Member or customer box', () => {
  it('names the people the lead is the same as and why', () => {
    show({}, known([person(), member1]));
    expect(screen.getByText('Asha Rao')).toBeInTheDocument();
    expect(screen.getByText('asha@blue.in · +91 98765 43210 · Same email address')).toBeInTheDocument();
    expect(screen.getByText('Same phone number')).toBeInTheDocument();
    expect(knownLabel({ kind: 'member', label: 'Team member' })).toBe('Already a team member');
  });

  it('says when nobody matches, also before the page told it', () => {
    show({}, known());
    expect(screen.getByText(/^Not a known member or customer/)).toBeInTheDocument();
  });

  it('says when nobody matches because the page told nothing', () => {
    show({}, undefined);
    expect(screen.getByText(/^Not a known member or customer/)).toBeInTheDocument();
  });

  it('shows the phones somebody is signed in on and when they were last seen', () => {
    show({}, known([person({ lastSeen: '2026-12-20T10:00:00Z', devices: [{ app: 'Shop', device: 'Pixel 9' }, { app: 'Bookings', device: '' }] })]));
    expect(screen.getByText('Shop, Pixel 9')).toBeInTheDocument();
    expect(screen.getByText('Bookings')).toBeInTheDocument();
    expect(screen.getByText(/Last seen/)).toBeInTheDocument();
  });

  it('names a person by email or phone when there is no name', async () => {
    show({}, known([person({ name: '' }), person({ key: 'ecomm.customers:c2', name: '', email: '', phone: '+91 90000 11111' })], [person({ key: 'ecomm.customers:c3', name: '' })]));
    expect(screen.getAllByText('asha@blue.in').length).toBeGreaterThan(0);
    expect(screen.getAllByText('+91 90000 11111').length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: '+91 90000 11111 is not the same person' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'asha@blue.in is the same person' })).toBeInTheDocument();
  });

  it('turns a match down and takes it back', async () => {
    const after = known([], [person()]);
    const { api, changed } = show({ [SAME]: after }, known([person()]));
    await userEvent.click(screen.getByRole('button', { name: 'Asha Rao is not the same person' }));
    expect(await screen.findByText('You said these are not the same person')).toBeInTheDocument();
    expect(api.to(SAME)[0]!.body).toEqual({ person: 'ecomm.customers:c1', same: false });
    expect(changed).toHaveLength(1);
    api.set(SAME, known([person({ via: 'hand', byHand: true })]));
    await userEvent.click(screen.getByRole('button', { name: 'Asha Rao is the same person' }));
    expect(await screen.findByText(/You said this is the same person/)).toBeInTheDocument();
    expect(api.to(SAME)[1]!.body).toEqual({ person: 'ecomm.customers:c1', same: true });
  });

  it('shows why a change could not be saved', async () => {
    show({ [SAME]: { status: 500, body: { error: 'Broken' } } }, known([person()]));
    await userEvent.click(screen.getByRole('button', { name: 'Asha Rao is not the same person' }));
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });
});

describe('Linking a person by hand', () => {
  const open = async () => {
    await userEvent.click(screen.getByRole('button', { name: 'This is the same person as…' }));
    return screen.findByRole('dialog');
  };

  it('searches the people and says which one the lead is', async () => {
    const { api, changed } = show({ [FIND]: { items: [person({ via: '' })] }, [SAME]: known([person({ via: 'hand', byHand: true })]) }, known());
    const dialog = await open();
    await userEvent.type(within(dialog).getByLabelText('Search the people of this organization'), 'a');
    expect(api.to(FIND)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText('Search the people of this organization'), 'sha');
    expect(await within(dialog).findByText('Asha Rao')).toBeInTheDocument();
    expect(api.to(FIND)[0]!.query.get('q')).toBe('asha');
    await userEvent.click(within(dialog).getByRole('button', { name: 'This is Asha Rao' }));
    expect(await screen.findByText('Saved: this is the same person')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByText(/You said this is the same person/)).toBeInTheDocument();
    expect(api.to(SAME)[0]!.body).toEqual({ person: 'ecomm.customers:c1', same: true });
    expect(changed).toHaveLength(1);
  });

  it('drops the answer to a search that was typed over', async () => {
    let release!: () => void;
    const gate = new Promise<void>((r) => { release = r; });
    const { api } = show({ [FIND]: async () => { await gate; return { items: [person({ name: 'Old Answer', via: '' })] }; } }, known());
    const dialog = await open();
    const box = within(dialog).getByLabelText('Search the people of this organization');
    await userEvent.type(box, 'ol');
    await waitFor(() => expect(api.to(FIND)).toHaveLength(1));
    api.set(FIND, { items: [] });
    await userEvent.type(box, 'd');
    release();
    expect(await within(dialog).findByText('Nobody found.')).toBeInTheDocument();
    expect(within(dialog).queryByText('Old Answer')).not.toBeInTheDocument();
  });

  it('says when nobody is found, forgets a short search and shows a failed one', async () => {
    const { api } = show({ [FIND]: { items: [] } }, known());
    const dialog = await open();
    const box = within(dialog).getByLabelText('Search the people of this organization');
    await userEvent.type(box, 'zz');
    expect(await within(dialog).findByText('Nobody found.')).toBeInTheDocument();
    await userEvent.clear(box);
    await waitFor(() => expect(within(dialog).queryByText('Nobody found.')).not.toBeInTheDocument());
    api.set(FIND, { status: 500, body: { error: 'Search is down' } });
    await userEvent.type(box, 'zz');
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('Search is down');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows why linking failed and keeps the dialog open', async () => {
    show({ [FIND]: { items: [person({ via: '' })] }, [SAME]: { status: 404, body: { error: 'That person is not known to the CRM. Search again.' } } }, known());
    const dialog = await open();
    await userEvent.type(within(dialog).getByLabelText('Search the people of this organization'), 'asha');
    await userEvent.click(await within(dialog).findByRole('button', { name: 'This is Asha Rao' }));
    expect(await screen.findByText('That person is not known to the CRM. Search again.')).toBeInTheDocument();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });
});
