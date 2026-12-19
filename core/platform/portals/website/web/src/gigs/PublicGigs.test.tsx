import { mockApi } from '@dashapp/platform-ui/testing';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { boardOf, PublicGigs } from './PublicGigs.tsx';
import { photo } from './samples.ts';

vi.setConfig({ testTimeout: 30_000 });

const P = '/api/public/o/acme';
const GET = `GET ${P}/gigs`;
const ME = `POST ${P}/freelancers/me`;
const fair = {
  id: 'g1', title: 'Shoot our fair', description: 'Bring a camera', categoryName: 'Photo', roles: ['Photographer'], city: 'Pune', area: 'Baner', place: null, budget: 5000, budgetPer: 'day', openings: 2,
  workStart: '2026-12-20', workEnd: null,
};
const stall = { ...fair, id: 'g2', title: 'Serve at our stall', budget: null, workStart: null, openings: 1 };
const board = (extra = {}) => ({
  org: 'Acme', intro: 'Work at our fairs', consent: 'I agree to this.', currency: 'INR', categories: [photo], cities: ['Pune'], items: [fair, stall], total: 2, page: 1, pageSize: 20, asksQuestion: false, ...extra,
});
const profile = { name: 'Asha Rao', phone: '+91 98765 43210', categories: ['photo', 'gone'], skills: ['Drone'], city: 'Pune', area: '', bio: '', portfolioUrl: '', experienceYears: 4, available: true };
const me = (extra = {}) => ({ email: 'asha@mail.in', profile, confirmed: true, interested: ['g2'], ...extra });
const open = () => render(<PublicGigs org="acme" />);
const come = (token: string | null) => { if (token) window.localStorage.setItem('gigs.me.acme', token); };
const click = async (name: string | RegExp) => userEvent.click(await screen.findByRole('button', { name }));
const type = (name: RegExp, text: string) => userEvent.type(screen.getByRole('textbox', { name }), text);
const idle = () => vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

const fill = async () => {
  await type(/^Email/, 'asha@mail.in');
  await type(/^Name/, 'Asha Rao');
  await type(/^Phone/, '9876543210');
  await userEvent.click(screen.getByRole('combobox', { name: /Kinds of work/ }));
  await userEvent.click(await screen.findByRole('option', { name: 'Photo' }));
  await userEvent.type(screen.getByRole('combobox', { name: /What can you do/ }), 'Drone{Enter}');
  await type(/^City/, 'Pune');
  await userEvent.click(screen.getByRole('checkbox', { name: 'I agree to this.' }));
};

beforeEach(() => {
  window.localStorage.clear();
  window.history.replaceState(null, '', '/gigs/acme');
});

describe('The public gig board', () => {
  it('knows its address', () => {
    expect(boardOf('/gigs/acme')).toBe('acme');
    expect(boardOf('/gigs/acme/')).toBe('acme');
    expect(boardOf('/o/acme/gigs')).toBeNull();
  });

  it('shows the open gigs and filters them', async () => {
    const api = mockApi({ [GET]: board({ total: 41 }) });
    open();
    expect(await screen.findByRole('heading', { name: 'Gigs at Acme' })).toBeInTheDocument();
    expect(screen.getByText('41 open gigs')).toBeInTheDocument();
    expect(screen.getByText('20 Dec 2026')).toBeInTheDocument();
    expect(screen.getAllByText('To agree')).toHaveLength(2);
    const last = () => Object.fromEntries(api.to(GET).at(-1)!.query);
    await click('Go to page 3');
    await vi.waitFor(() => expect(last()).toEqual({ page: '3' }));
    await type(/Search/, 'fair');
    for (const [label, option] of [['Category', 'Photo'], ['City', 'Pune']] as const) {
      await userEvent.click(screen.getByRole('combobox', { name: label }));
      await userEvent.click(await screen.findByRole('option', { name: option }));
    }
    api.set(GET, board({ items: [], total: 0 }));
    await vi.waitFor(() => expect(last()).toEqual({ q: 'fair', category: 'photo', city: 'Pune', page: '1' }));
  });

  it('says when nothing matches, when it is closed and when it fails', async () => {
    const api = mockApi({ [GET]: board({ items: [], total: 0 }) });
    const { unmount } = open();
    expect(await screen.findByText(/No open gig matches/)).toBeInTheDocument();
    unmount();
    api.set(GET, { status: 404, body: { error: 'There is no gig board here.' } });
    const closed = open();
    expect(await screen.findByText('There is no gig board here now.')).toBeInTheDocument();
    closed.unmount();
    api.set(GET, { status: 500, body: { error: 'Try later' } });
    open();
    expect(await screen.findByText('Try later')).toBeInTheDocument();
    api.set(GET, board());
    await click('Try again');
    expect(await screen.findByText('Shoot our fair')).toBeInTheDocument();
  });

  it('lets someone join, and tells them to look into their email', async () => {
    const JOIN = `POST ${P}/freelancers`;
    const api = mockApi({ [GET]: board(), [JOIN]: { message: 'Check your email.' } });
    open();
    // Someone without a profile who is interested joins first.
    await click('I’m interested in Shoot our fair');
    await click('Join');
    expect(await screen.findByText('Agree to this to join')).toBeInTheDocument();
    expect(screen.getByText('Add at least one skill')).toBeInTheDocument();
    expect(api.to(JOIN)).toHaveLength(0);
    await fill();
    await click('Join');
    expect(await screen.findByText('Check your email.')).toBeInTheDocument();
    expect(api.to(JOIN)[0]!.body).toMatchObject({ name: 'Asha Rao', email: 'asha@mail.in', phone: '+91 9876543210', categories: ['photo'], skills: ['Drone'], consent: true, experienceYears: 0, website: '' });
    await click('Close');
    await idle();
  });

  it('asks the sum again after a wrong one', async () => {
    const SUM = `GET ${P}/challenge`;
    const api = mockApi({
      [GET]: board({ asksQuestion: true }), [SUM]: { challenge: 'c1', question: 'How much is 1 plus 2?' },
      [`POST ${P}/freelancers`]: { status: 422, body: { error: 'Check the fields', fields: { answer: 'That is not the sum. Try the new one.' } } },
    });
    open();
    await click('Join as a freelancer');
    await screen.findByRole('textbox', { name: /How much is 1 plus 2/ });
    await fill();
    await type(/How much is 1 plus 2/, '4');
    api.set(SUM, { challenge: 'c2', question: 'How much is 2 plus 2?' });
    await click('Join');
    expect(await screen.findByText('That is not the sum. Try the new one.')).toBeInTheDocument();
    expect(await screen.findByRole('textbox', { name: /How much is 2 plus 2/ })).toBeInTheDocument();
    expect(api.to(`POST ${P}/freelancers`)[0]!.body).toMatchObject({ challenge: 'c1', answer: '4' });
  });

  it('sends the private link again', async () => {
    const LINK = `POST ${P}/freelancers/link`;
    const api = mockApi({ [GET]: board(), [LINK]: { message: 'It is on the way.' } });
    open();
    await click('Join as a freelancer');
    await click('I have a profile already');
    await type(/^Email/, 'asha@mail.in');
    await click('Send');
    expect(await screen.findByText('It is on the way.')).toBeInTheDocument();
    expect(api.to(LINK)[0]!.body).toEqual({ email: 'asha@mail.in' });
    await click('Close');
    await idle();
  });

  it('opens the profile from the link in the email and keeps it', async () => {
    window.history.replaceState(null, '', '/gigs/acme#me=secret');
    const SAVE = `POST ${P}/freelancers/me/save`;
    const api = mockApi({ [GET]: board(), [ME]: me({ confirmed: false, interested: [] }), [SAVE]: me({ interested: [] }) });
    open();
    const dialog = within(await screen.findByRole('dialog', { name: 'My profile' }));
    expect(window.location.hash).toBe('');
    expect(window.localStorage.getItem('gigs.me.acme')).toBe('secret');
    expect(dialog.getByRole('button', { name: 'gone' })).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await idle();
    // Not saved yet: a tap on a gig and the line above both lead back to it.
    await click('I’m interested in Shoot our fair');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'My profile' })).getByRole('button', { name: 'Cancel' }));
    await idle();
    await click('Finish it');
    await click('Save and finish');
    expect(await screen.findByText('Your profile is saved.')).toBeInTheDocument();
    expect(api.to(SAVE)[0]!.body).toMatchObject({ token: 'secret', profile: { name: 'Asha Rao', experienceYears: 4 } });
    expect(screen.queryByText(/Your profile is not finished/)).not.toBeInTheDocument();
  });

  it('says I am interested with one tap, and takes it back', async () => {
    come('secret');
    const TAP = `POST ${P}/gigs/g1/interest`;
    const api = mockApi({ [GET]: board(), [ME]: me({ interested: [] }), [TAP]: me({ interested: ['g1'] }) });
    open();
    expect(await screen.findByRole('button', { name: 'My profile' })).toBeInTheDocument();
    await click('I’m interested in Shoot our fair');
    expect(await screen.findByText('They know that you are interested.')).toBeInTheDocument();
    expect(screen.getByText('You are interested')).toBeInTheDocument();
    expect(api.to(TAP)[0]!.body).toEqual({ token: 'secret', message: '', interested: true });
    api.set(TAP, me({ interested: [] }));
    await click('More about Shoot our fair');
    expect(await screen.findByText('Bring a camera')).toBeInTheDocument();
    await click('Not interested any more');
    expect(await screen.findByText('You are not on this gig any more.')).toBeInTheDocument();
    expect(api.to(TAP)[1]!.body).toMatchObject({ interested: false });
    await idle();
    api.set(TAP, { status: 422, body: { error: 'This gig is closed.' } });
    await click('More about Shoot our fair');
    await type(/A few words about you/, 'I have a drone');
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'I’m interested' }));
    expect(await screen.findByText('This gig is closed.')).toBeInTheDocument();
    expect(api.to(TAP)[2]!.body).toMatchObject({ message: 'I have a drone' });
    await idle();
    await click('More about Serve at our stall');
    await click('Cancel');
    await idle();
  });

  it('takes the profile down', async () => {
    come('secret');
    const GONE = `POST ${P}/freelancers/me/withdraw`;
    const api = mockApi({ [GET]: board(), [ME]: me(), [GONE]: { status: 500, body: { error: 'Not now' } } });
    open();
    await click('My profile');
    expect(await screen.findByText('You are interested in 1 gig.')).toBeInTheDocument();
    await click('Take my profile down');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Take your profile down?' })).getByRole('button', { name: 'Cancel' }));
    expect(api.to(GONE)).toHaveLength(0);
    for (const told of ['Not now', 'Your profile is deleted.']) {
      await click('Take my profile down');
      await click('Take it down');
      expect(await screen.findByText(told)).toBeInTheDocument();
      api.set(GONE, { ok: true });
    }
    expect(window.localStorage.getItem('gigs.me.acme')).toBeNull();
    expect(await screen.findByRole('button', { name: 'Join as a freelancer' })).toBeInTheDocument();
  });

  it('can be left while the board is closed', async () => {
    come('secret');
    mockApi({ [GET]: { status: 404, body: { error: 'Closed' } }, [ME]: me(), [`POST ${P}/freelancers/me/withdraw`]: { ok: true } });
    open();
    await click('Take my profile down');
    await click('Take it down');
    expect(await screen.findByText('Your profile is deleted.')).toBeInTheDocument();
    expect(screen.queryByText('My profile')).not.toBeInTheDocument();
  });

  it('forgets a link that does not work any more, but not for a short failure', async () => {
    come('old');
    const api = mockApi({ [GET]: board(), [ME]: { status: 500, body: { error: 'Try later' } } });
    const { unmount } = open();
    expect(await screen.findByText('Try later')).toBeInTheDocument();
    expect(window.localStorage.getItem('gigs.me.acme')).toBe('old');
    unmount();
    api.set(ME, { status: 404, body: { error: 'Gone' } });
    open();
    await click('Send a new link');
    expect(await screen.findByRole('dialog', { name: 'Send my private link' })).toBeInTheDocument();
    expect(window.localStorage.getItem('gigs.me.acme')).toBeNull();
  });
});
