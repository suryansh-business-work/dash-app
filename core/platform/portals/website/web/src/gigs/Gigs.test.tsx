import { checkForm, mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, admin } from '../fixtures.ts';
import { Gigs } from './Gigs.tsx';
import { gigForm, gigSchema, needed, NO_CONTACT, pay, where, workDays } from './model.ts';
import { asha, list, old, om, row, setup } from './samples.ts';

vi.setConfig({ testTimeout: 30_000 });

const GET = `GET ${API}/gigs`;
const open = (path = '/o/acme/gigs') => renderPage(<Gigs title="Gigs" />, { ...admin, path });
const pick = async (label: string, option: string) => {
  await userEvent.click(await screen.findByRole('combobox', { name: new RegExp(`^${label}`) }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const menu = async (name: string, item: string) => {
  await userEvent.click(await screen.findByRole('button', { name: `${name} actions` }));
  await userEvent.click(await screen.findByRole('menuitem', { name: item }));
};
const type = (label: RegExp | string, text: string) => userEvent.type(screen.getByRole('textbox', { name: label }), text);

describe('A gig in words and its rules', () => {
  it('says when, where and how much', () => {
    expect(workDays({ workStart: '2026-12-20', workEnd: '2026-12-21' })).toBe('20 Dec 2026 to 21 Dec 2026');
    expect(workDays({ workStart: '2026-12-20', workEnd: '2026-12-20' })).toBe('20 Dec 2026');
    expect(workDays({ workStart: null, workEnd: null })).toBe('');
    expect(pay({ budget: null })).toBe('');
    expect(pay({ budget: 5000, budgetPer: 'day' }, 'INR')).toMatch(/5,000.* a day$/);
    expect(pay({ budget: 5000, budgetPer: 'gig' }, 'INR')).toMatch(/5,000(\.00)?$/);
    expect(where({ place: null, area: 'Baner', city: 'Pune' })).toBe('Baner, Pune');
    expect(needed({ openings: 1 })).toBe('1 person');
  });

  it('refuses what the server refuses', () => {
    const schema = gigSchema((id) => (id === 'photo' ? ['Photographer'] : []));
    const good = { ...gigForm(null), title: 'Shoot our fair', category: 'photo', roles: ['Photographer'], city: 'Pune' };
    expect(checkForm(schema, good).value).toMatchObject({ budget: null, openings: 1 });
    expect(checkForm(schema, { ...good, category: 'other', roles: [] }).errors).toEqual({});
    expect(checkForm(schema, { ...good, roles: [], title: '', city: '', workEnd: '2026-12-20', openings: '1.5', description: 'Call 98765 43210' }).errors).toEqual({
      roles: 'Pick at least one role', title: 'Say what the work is', city: 'City is required', workStart: 'Enter the first day too', openings: 'Enter a whole number from 1 to 1000',
      description: NO_CONTACT,
    });
    expect(checkForm(schema, { ...good, workStart: '2026-12-20', workEnd: '2026-12-19' }).errors).toEqual({ workEnd: 'The last day is before the first' });
    expect(gigForm(row('g1', { budget: null }).gig)).toMatchObject({ budget: '', openings: '2', roles: ['Photographer'] });
  });
});

describe('Gigs', () => {
  it('shows the numbers, and each opens its list', async () => {
    mockApi({ [GET]: list([row('g1'), row('g2', { title: 'Cook for us', status: 'closed', category: 'food', city: 'Goa', area: null, workStart: null, workEnd: null, budget: null, poster: 'Kiran' }), row('g3', { title: 'Last fair' }, { over: true })]) });
    open();
    expect(await screen.findByRole('link', { name: 'Freelancers 15' })).toHaveAttribute('href', '/o/acme/freelancers');
    expect(screen.getByRole('link', { name: 'Categories 17' })).toHaveAttribute('href', '/o/acme/gig-settings');
    expect(screen.getByText('People who posted')).toBeInTheDocument();
    expect(screen.getByLabelText('Board link')).toHaveValue('https://website.test/gigs/acme');
    expect(screen.getByText('Over')).toBeInTheDocument();
    expect(screen.getByText('Kiran')).toBeInTheDocument();
    expect(screen.getAllByText('To agree')).toHaveLength(2);
    for (const header of ['Status', 'When', 'Budget', 'Posted']) await userEvent.click(screen.getByRole('button', { name: header }));
    await userEvent.click(screen.getByRole('link', { name: 'Closed 12' }));
    expect(screen.queryByText('Shoot our fair')).not.toBeInTheDocument();
    expect(screen.getByText('Cook for us')).toBeInTheDocument();
    await pick('Status', 'All');
    await pick('City', 'Pune');
    expect(screen.queryByText('Cook for us')).not.toBeInTheDocument();
    await pick('City', 'Every city');
    await pick('Status', 'Open');
    await pick('Category', 'Other');
    expect(await screen.findByText('No gig matches.')).toBeInTheDocument();
  });

  it('sends people to the settings while there are no categories', async () => {
    mockApi({ [GET]: list([], { setup: { ...setup, open: false, categories: [] } }) });
    open('/o/acme/gigs?edit=new');
    expect(await screen.findByRole('link', { name: 'Gig settings' })).toHaveAttribute('href', '/o/acme/gig-settings');
    expect(screen.getByRole('button', { name: 'New gig' })).toBeDisabled();
    expect(screen.getByText('No gigs yet.')).toBeInTheDocument();
    expect(screen.queryByLabelText('Board link')).not.toBeInTheDocument();
  });

  it('posts a new gig', async () => {
    const api = mockApi({ [GET]: list([]), [`POST ${API}/gigs`]: {} });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'New gig' }));
    await type(/What is the work/, 'Shoot our fair');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('City is required')).toBeInTheDocument();
    expect(api.to(`POST ${API}/gigs`)).toHaveLength(0);
    await type(/^City/, 'Pune');
    await pick('Category', 'Other');
    expect(screen.getByText('This category has no roles')).toBeInTheDocument();
    await pick('Category', 'Photo');
    await pick('Roles', 'Editor');
    await userEvent.click(screen.getByRole('button', { name: 'Money' }));
    await type(/^Budget/, '2500');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The gig is on the board')).toBeInTheDocument();
    expect(api.to(`POST ${API}/gigs`)[0]!.body).toMatchObject({ values: { title: 'Shoot our fair', category: 'photo', roles: ['Editor'], city: 'Pune', budget: 2500, openings: 1 } });
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('keeps an old category in the form, and says when someone else saved first', async () => {
    const api = mockApi({ [GET]: list([row('g1', { category: old.id, roles: ['Printer', 'Binder'] })]), [`PUT ${API}/gigs/g1`]: { status: 409, body: { error: 'Conflict' } } });
    open();
    await menu('Shoot our fair', 'Edit');
    const dialog = within(await screen.findByRole('dialog', { name: 'Edit gig' }));
    expect(dialog.getByRole('combobox', { name: /^Category/ })).toHaveTextContent('Old');
    expect(dialog.getByRole('button', { name: 'Binder' })).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText(/Someone else changed this gig/)).toBeInTheDocument();
    expect(api.to(`PUT ${API}/gigs/g1`)[0]!.body).toMatchObject({ version: 4 });
    api.set(`PUT ${API}/gigs/g1`, {});
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Gig saved')).toBeInTheDocument();
    await menu('Shoot our fair', 'Edit');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Edit gig' })).getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('closes, opens, accepts and deletes from the list', async () => {
    const rows = [row('g1'), row('g2', { title: 'Shut', status: 'closed' }, { interests: 0 }), row('g3', { title: 'Wait', status: 'review' }), row('g4', { title: 'No', status: 'rejected' })];
    const gone = { status: 500, body: { error: 'Not now' } };
    const api = mockApi({ [GET]: list(rows), [`POST ${API}/gigs/g1/status`]: {}, [`POST ${API}/gigs/g2/status`]: {}, [`POST ${API}/gigs/g3/status`]: {}, [`POST ${API}/gigs/g4/status`]: gone, [`DELETE ${API}/gigs/g1`]: {}, [`DELETE ${API}/gigs/g2`]: gone });
    open();
    // One that fails says why and loads nothing again.
    await menu('No', 'Accept');
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    expect(api.to(GET)).toHaveLength(1);
    for (const [name, item, id, status] of [['Shoot our fair', 'Close', 'g1', 'closed'], ['Shut', 'Open again', 'g2', 'open'], ['Wait', 'Accept', 'g3', 'open']] as const) {
      await menu(name, item);
      await vi.waitFor(() => expect(api.to(`POST ${API}/gigs/${id}/status`)[0]?.body).toEqual({ status }));
    }
    await vi.waitFor(() => expect(api.to(GET)).toHaveLength(4));
    await menu('Shut', 'Delete');
    expect(await screen.findByText('It leaves the board for good.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await vi.waitFor(() => expect(api.to(`DELETE ${API}/gigs/g2`)).toHaveLength(1));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await menu('Shoot our fair', 'Delete');
    expect(await screen.findByText(/1 person showed interest/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await vi.waitFor(() => expect(api.to(GET)).toHaveLength(5));
  });

  it('tells a partner why a gig is not accepted', async () => {
    const api = mockApi({ [GET]: list([row('g3', { title: 'Wait', status: 'review' })]), [`POST ${API}/gigs/g3/status`]: {} });
    open();
    await menu('Wait', 'Do not accept');
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await menu('Wait', 'Do not accept');
    await userEvent.click(await screen.findByRole('button', { name: 'Do not accept' }));
    expect(await screen.findByText('Tell the partner why')).toBeInTheDocument();
    await type(/Why/, 'Say what you pay');
    await userEvent.click(screen.getByRole('button', { name: 'Do not accept' }));
    await vi.waitFor(() => expect(api.to(`POST ${API}/gigs/g3/status`)[0]?.body).toEqual({ status: 'rejected', note: 'Say what you pay' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows who is interested, and a contact only with a reason', async () => {
    const people = { items: [{ ...asha, id: 'i1', message: 'I have a drone', at: '2026-12-02T10:00:00Z' }, { ...om, id: 'i2', message: '', at: '2026-12-02T10:00:00Z' }] };
    const CONTACT = `POST ${API}/gig-contacts`;
    const api = mockApi({
      [GET]: list([row('g1', { postedBy: 'partner', poster: 'Kiran', status: 'rejected', reviewNote: 'Say what you pay' })]), [`GET ${API}/gigs/g1/interests`]: people,
      [CONTACT]: { name: 'Asha Rao', email: 'asha@mail.in', phone: '+91 98765 43210' },
    });
    open();
    await userEvent.click(await screen.findByText('Shoot our fair'));
    expect(await screen.findByText('I have a drone')).toBeInTheDocument();
    expect(screen.getByText('Not accepted: Say what you pay')).toBeInTheDocument();
    expect(screen.getByText('Baner, Pune · 10 years of experience')).toBeInTheDocument();
    expect(screen.getByText('Pune · New to this work')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'See their work' })).toHaveAttribute('href', 'https://asha.test');
    await userEvent.click(screen.getByRole('button', { name: 'Show the contact of Asha Rao' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Show contact' }));
    expect(await screen.findByText('Say why you need it')).toBeInTheDocument();
    await type(/Why do you need it/, 'To call her about the fair');
    await userEvent.click(screen.getByRole('button', { name: 'Show contact' }));
    expect(await screen.findByRole('link', { name: '+91 98765 43210' })).toHaveAttribute('href', 'tel:+919876543210');
    expect(screen.getByRole('link', { name: 'asha@mail.in' })).toBeInTheDocument();
    expect(api.to(CONTACT)[0]!.body).toEqual({ freelancer: 'f1', gig: 'g1', reason: 'To call her about the fair' });
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Asha Rao' })).getByRole('button', { name: 'Close' }));
    api.set(CONTACT, { name: 'Kiran', email: 'kiran@partner.in', phone: '' });
    await userEvent.click(await screen.findByRole('button', { name: 'Contact the partner' }));
    await type(/Why do you need it/, 'To ask about pay');
    await userEvent.click(screen.getByRole('button', { name: 'Show contact' }));
    expect(await screen.findByRole('link', { name: 'kiran@partner.in' })).toBeInTheDocument();
    expect(api.to(CONTACT)[1]!.body).toEqual({ gig: 'g1', reason: 'To ask about pay' });
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Kiran' })).getByRole('button', { name: 'Close' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Shoot our fair' })).getByRole('button', { name: 'Close' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('offers no contact to who may not see it', async () => {
    const people = { items: [{ ...asha, id: 'i1', message: '', at: '2026-12-02T10:00:00Z' }] };
    const api = mockApi({ [GET]: list([row('g1', { postedBy: 'partner' }), row('g2', { title: 'New one' })], { canReveal: false }), [`GET ${API}/gigs/g1/interests`]: people, [`GET ${API}/gigs/g2/interests`]: { items: [] } });
    open('/o/acme/gigs?gig=g1');
    expect(await screen.findByText('Asha Rao')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /contact/i })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await menu('New one', 'See who is interested');
    expect(await screen.findByText(/Nobody yet/)).toBeInTheDocument();
    expect(api.to(GET)).toHaveLength(1);
  });
});
