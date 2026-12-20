import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { definition } from '../fixtures.ts';
import { waitlistOrg, type Counts, type Open } from './api.ts';
import { Waitlist } from './Waitlist.tsx';
import { WaitlistPage } from './WaitlistPage.tsx';

const at = '/api/o/acme/admin/waitlist';
const form = '/api/p/acme/waitlist';
const none = { waiting: 0, told: 0, skipped: 0, failed: 0 };
const counts: Counts = {
  page: 'https://admin.test/waitlist/acme',
  places: [
    { id: 'p1', name: 'Camp', city: 'Pune', status: 'coming-soon', date: '2027-01-31', target: 10, people: { waiting: 60, told: 1, skipped: 1, failed: 0 } },
    { id: 'p2', name: 'Goa', city: 'Goa', status: 'planned', date: null, target: null, people: none },
  ],
  cities: [{ key: 'delhi', city: 'Delhi', people: { ...none, waiting: 2 } }],
};
const open: Open = { org: 'Acme', places: [{ id: 'p1', name: 'Camp', city: 'Pune', date: '2027-01-31', note: 'Near the station' }, { id: 'p2', name: 'Goa', city: 'Goa', date: null, note: '' }] };
const show = (role: 'owner' | 'member' = 'owner') => renderPage(<Waitlist title="Launch waitlist" />, { definition, session: sessionAs('admin', role), path: '/o/acme' });
const dialog = async () => within(await screen.findByRole('dialog'));

describe('the list', () => {
  it('counts who waits, and keeps it from plain members', async () => {
    const api = mockApi({ [`GET ${at}`]: { status: 500, body: { error: 'Broken' } } });
    const first = show('member');
    expect(screen.getByText(/Only organization owners and admins see who waits/)).toBeInTheDocument();
    expect(api.calls).toEqual([]);
    first.unmount();
    const second = show();
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    api.set(`GET ${at}`, counts);
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('60 of 10')).toBeInTheDocument();
    expect(screen.getByText('62')).toBeInTheDocument();
    expect(screen.getByText(/^Coming soon · /)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Tell them: Goa' })).toBeDisabled();
    expect(screen.getByRole('link', { name: counts.page })).toHaveAttribute('href', counts.page);
    second.unmount();
    api.set(`GET ${at}`, { ...counts, places: [], cities: [] });
    show();
    expect(await screen.findByText(/No planned places/)).toBeInTheDocument();
    expect(screen.getByText('Nobody asked for another city yet.')).toBeInTheDocument();
  });

  it('tells them once the place opens', async () => {
    const api = mockApi({ [`GET ${at}`]: counts, [`POST ${at}/launch`]: { sent: 50, left: 10 } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Tell them: Camp' }));
    const d = await dialog();
    expect(d.getByText(/60 people get one email each/)).toBeInTheDocument();
    await userEvent.clear(d.getByLabelText(/Subject/));
    await userEvent.click(d.getByRole('button', { name: 'Send the emails' }));
    expect(await d.findByText('Use from 1 to 150 characters.')).toBeInTheDocument();
    await userEvent.type(d.getByLabelText(/Subject/), 'Open!');
    await userEvent.click(d.getByRole('button', { name: 'Send the emails' }));
    expect(await screen.findByText('50 emails are on their way. 10 people still wait: send again for the rest.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/launch`)[0]!.body).toMatchObject({ place: 'p1', city: '', subject: 'Open!' });
    api.set(`POST ${at}/launch`, { sent: 2, left: 0 });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Tell them: Delhi' }));
    await userEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Tell them: Delhi' }));
    await userEvent.click((await dialog()).getByRole('button', { name: 'Send the emails' }));
    expect(await screen.findByText('2 emails are on their way.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/launch`)[1]!.body).toMatchObject({ place: '', city: 'delhi' });
  });

  it('shows who waits, and takes somebody off', async () => {
    const who = (email: string, status: string, error = '', name = '') => ({ email, status, error, name, at: '2026-12-01T10:00:00Z' });
    const people = { items: [who('gita@rao.test', 'waiting', '', 'Gita'), who('ravi@rao.test', 'failed', 'No such mailbox')], total: 60, pageSize: 25 };
    const api = mockApi({ [`GET ${at}`]: counts, [`GET ${at}/people`]: { status: 500, body: { error: 'Broken' } }, [`POST ${at}/remove`]: { status: 404, body: { error: 'Gone already.' } } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'See who waits: Camp' }));
    const d = await dialog();
    expect(await d.findByText('Broken')).toBeInTheDocument();
    api.set(`GET ${at}/people`, people);
    await userEvent.click(d.getByRole('button', { name: 'Try again' }));
    expect(await d.findByText('Gita')).toBeInTheDocument();
    expect(d.getByTitle('No such mailbox')).toHaveTextContent('Not reached');
    await userEvent.click(d.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(Object.fromEntries(api.calls.at(-1)!.query)).toEqual({ place: 'p1', page: '2' }));
    const off = async (answer: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Take off gita@rao.test' }));
      await userEvent.click(await screen.findByRole('button', { name: answer }));
    };
    await off('Cancel');
    await off('Take it off');
    expect(await screen.findByText('Gone already.')).toBeInTheDocument();
    api.set(`POST ${at}/remove`, new Response(null, { status: 204 }));
    const loads = api.to(`GET ${at}/people`).length;
    await off('Take it off');
    await waitFor(() => expect(api.to(`GET ${at}/people`).length).toBeGreaterThan(loads));
    expect(api.to(`POST ${at}/remove`)[0]!.body).toEqual({ place: 'p1', city: '', email: 'gita@rao.test' });
    await userEvent.click(await screen.findByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});

describe('the public page', () => {
  it('knows its address', () => {
    expect([waitlistOrg('/waitlist/acme'), waitlistOrg('/waitlist/acme/'), waitlistOrg('/o/acme'), waitlistOrg('/waitlist/')]).toEqual(['acme', 'acme', null, null]);
  });

  it('says when there is none, and when it broke', async () => {
    const api = mockApi({});
    const first = renderPage(<WaitlistPage org="acme" />);
    expect(await screen.findByText('There is no page at this address.')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${form}`, { status: 500, body: { error: 'Broken' } });
    renderPage(<WaitlistPage org="acme" />);
    expect(await screen.findByText('Broken')).toBeInTheDocument();
  });

  it('takes an address for a place, and for another city', async () => {
    const api = mockApi({ [`GET ${form}`]: open, [`POST ${form}`]: { ok: true } });
    renderPage(<WaitlistPage org="acme" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Tell me when you open' }));
    expect(await screen.findByText('Choose where.')).toBeInTheDocument();
    expect(screen.getByText('Enter an email address like name@example.com.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('radio', { name: /^Camp · Pune · opens/ }));
    expect(screen.getByText('Near the station')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Your email/), 'gita@rao.test');
    await userEvent.click(screen.getByRole('button', { name: 'Tell me when you open' }));
    expect(await screen.findByText('Thank you. We write to gita@rao.test when we open.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add another place' }));
    await userEvent.click(await screen.findByRole('radio', { name: 'Somewhere else' }));
    await userEvent.type(screen.getByLabelText(/Your email/), 'gita@rao.test');
    await userEvent.click(screen.getByRole('button', { name: 'Tell me when you open' }));
    expect(await screen.findByText('Enter your city.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Your city/), 'Delhi');
    await userEvent.click(screen.getByRole('button', { name: 'Tell me when you open' }));
    expect(await screen.findByText(/Thank you/)).toBeInTheDocument();
    expect(api.to(`POST ${form}`).map((c) => c.body)).toEqual([
      { place: 'p1', city: '', email: 'gita@rao.test', name: '', website: '' }, { place: '', city: 'Delhi', email: 'gita@rao.test', name: '', website: '' },
    ]);
  });

  it('asks for the city when no place is planned', async () => {
    mockApi({ [`GET ${form}`]: { ...open, places: [] } });
    renderPage(<WaitlistPage org="acme" />);
    expect(await screen.findByLabelText(/Your city/)).toBeInTheDocument();
    expect(screen.queryByRole('radio')).toBeNull();
  });
});
