import { checkForm, mockApi } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it } from 'vitest';
import type { Gig, GigDesk, Home, Interested, Post } from './api.ts';
import { Area } from './Area.tsx';
import { gigSchema, reasonSchema } from './schemas.ts';

const side = '/api/partner/acme/rao';
const at = `${side}/gigs`;
const home = {
  org: 'Acme', logo: null, name: 'Rao Foods', email: 'gita@rao.test', word: 'Supplier', kinds: [], services: [], papers: [], maxMb: 1, maxFiles: 2, open: 0, waiting: 0,
  money: { currency: 'USD', paid: 0, coming: 0, waiting: 0 }, trend: { months: [], earned: [], paid: [] }, recent: [], gigs: true, bookings: null, phone: null,
} satisfies Home;
const gig: Gig = {
  title: 'Shoot our fair', description: 'Two long days', category: 'photo', roles: ['Photographer'], workStart: '2099-12-20', workEnd: '2099-12-21', city: 'Pune', area: 'Baner', place: 'Town hall',
  budget: 5000, budgetPer: 'day', openings: 2,
};
const asha: Interested = {
  id: 'i1', name: 'Asha', categories: ['Photo'], skills: ['Light', 'Print'], city: 'Pune', area: 'Baner', bio: 'I shoot fairs.', portfolioUrl: 'https://asha.test', experienceYears: 3, available: true,
  message: 'I am free', contact: '', problem: '',
};
const ben: Interested = { ...asha, id: 'i2', name: 'Ben', categories: [], skills: [], city: '', area: '', bio: '', portfolioUrl: '', experienceYears: 0, available: false, message: '' };
const post = (more: Partial<Post> = {}): Post => ({ id: 'p1', status: 'open', note: '', gig, interests: [], madeAt: '2026-12-01T10:00:00Z', ask: null, ...more });
const asked = (state: 'sent' | 'late' | 'refused', more: Partial<NonNullable<Post['ask']>> = {}) => ({ action: 'save', state, problem: '', fields: {}, gig: null, ...more });
const desk = (posts: Post[], more: Partial<GigDesk> = {}): GigDesk => ({
  review: true, currency: 'USD', posts,
  categories: [{ id: 'photo', name: 'Photo', description: 'Pictures of any kind', roles: ['Photographer', 'Editor'] }, { id: 'other', name: 'Other work', description: '', roles: [] }], ...more,
});

const open = (data: unknown, where = '', more = {}) => {
  const api = mockApi({ [`GET ${side}`]: home, [`GET ${at}`]: data, ...more });
  const page = render(<MemoryRouter initialEntries={[`/partner/acme/rao?selectedtab=gigs${where}`]}><Area /></MemoryRouter>);
  return { api, page };
};
const press = async (name: string | RegExp) => userEvent.click(await screen.findByRole('button', { name }));
const pick = async (label: RegExp, option: string) => {
  await userEvent.click(screen.getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

describe('my gigs', () => {
  it('lists each gig with where it stands, and is not there when the organization takes none', async () => {
    const posts = [
      post({ interests: [asha, ben] }),
      post({ id: 'p2', status: 'rejected', note: 'Say more about it', gig: { ...gig, title: 'Two' }, interests: [asha] }),
      post({ id: 'p3', status: 'closed' }), post({ id: 'p4', status: 'review', ask: asked('late') }),
      post({ id: 'p5', gig: { ...gig, workStart: '2020-01-01', workEnd: '' } }), post({ id: 'p6', status: 'odd', gig: { ...gig, workStart: '', workEnd: '' }, ask: asked('refused', { problem: 'Close one first.' }) }),
      post({ id: 'p7', status: 'new', ask: asked('refused', { problem: 'Check the highlighted fields.', fields: { city: 'Leave it out' } }) }),
    ];
    const first = open(desk(posts));
    const list = within(await screen.findByRole('list', { name: 'My gigs' }));
    for (const text of [
      'On the board', '2 people are interested', 'Not accepted', 'Why it was not accepted: Say more about it', '1 person is interested', 'Closed', 'Waits for a look', 'Over', 'odd', 'To correct',
      'Some fields need a correction. Choose “Change” on the page of this gig to see them.', 'This did not work: Close one first.',
    ]) expect(list.getByText(text)).toBeInTheDocument();
    expect(list.getByText(/The answer takes longer than usual/)).toBeInTheDocument();
    expect(screen.getByText(/Someone looks at it before/)).toBeInTheDocument();
    first.page.unmount();

    const second = open(desk([], { review: false, categories: [] }));
    expect(await screen.findByText('You have not posted a gig yet.')).toBeInTheDocument();
    expect(screen.getByText(/It goes on the board at once/)).toBeInTheDocument();
    expect(screen.getByText(/You cannot post a gig yet/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Post a gig' })).toBeNull();
    second.page.unmount();

    const third = open({ status: 500, body: { error: 'Broken' } });
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    third.page.unmount();

    open(desk([]), '', { [`GET ${side}`]: { ...home, gigs: false } });
    await screen.findByRole('tab', { name: 'Money' });
    expect(screen.queryByRole('tab', { name: 'My gigs' })).toBeNull();
  });

  it('posts a gig once, shows what the server says, and the answer when it comes', async () => {
    const { api } = open(desk([]), '', { [`POST ${at}`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { city: 'City is required' } } } });
    await press('Post a gig');
    await press('Cancel');
    await press('Post a gig');
    const form = await screen.findByRole('form', { name: 'Post a gig' });
    await press('Send the gig');
    expect(await within(form).findByText('Say what the work is')).toBeInTheDocument();
    expect(within(form).getByText('Choose the kind of work')).toBeInTheDocument();
    expect(within(form).queryByLabelText(/Roles/)).toBeNull();
    await userEvent.type(within(form).getByLabelText(/What is the work/), 'Shoot it');
    await userEvent.type(within(form).getByLabelText(/^City/), 'Pune');
    await pick(/Kind of work/, 'Photo');
    expect(within(form).getByText('Pictures of any kind')).toBeInTheDocument();
    await press('Send the gig');
    expect(await within(form).findByText('Pick at least one role')).toBeInTheDocument();
    await pick(/Roles/, 'Editor');
    await press('Send the gig');
    expect(await within(form).findByText('City is required')).toBeInTheDocument();
    await userEvent.type(within(form).getByLabelText(/^City/), ' city');
    const sent = post({ status: 'new', ask: asked('sent') });
    api.set(`POST ${at}`, sent);
    api.set(`GET ${at}`, desk([sent]));
    await press('Send the gig');
    expect(await screen.findByText('We wait for the answer. It shows here by itself.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Change' })).toBeDisabled();
    const [one, two] = api.to(`POST ${at}`).map((c) => c.body as { key: string; gig: Gig });
    expect(two).toEqual({
      key: one!.key,
      gig: { title: 'Shoot it', category: 'photo', roles: ['Editor'], description: '', workStart: '', workEnd: '', city: 'Pune city', area: '', place: '', budget: null, budgetPer: 'gig', openings: 1 },
    });
    // The answer came, and then the new state.
    api.set(`GET ${at}`, desk([post({ status: 'new' })]));
    await waitFor(() => expect(screen.queryByText(/We wait for the answer/)).toBeNull(), { timeout: 10_000 });
    api.set(`GET ${at}`, desk([post()]));
    expect(await screen.findByText('On the board', undefined, { timeout: 10_000 })).toBeInTheDocument();
    expect(screen.getByText('$5,000.00 · A day')).toBeInTheDocument();
  }, 40_000);

  it('corrects what was refused, with what is wrong at each field', async () => {
    const fields = { title: 'Leave it out', city: 'We are not there' };
    const ask = asked('refused', { problem: 'Check the highlighted fields.', fields, gig: { ...gig, title: 'Call us', category: 'gone', roles: ['Cook'], budget: null } });
    const { api } = open(desk([post({ ask })]), '&gig=p1', { [`PUT ${at}/p1`]: post({ ask: asked('sent') }) });
    await press('Change');
    await press('Cancel');
    await press('Change');
    const form = await screen.findByRole('form', { name: 'Change this gig' });
    expect(await within(form).findByText('Leave it out')).toBeInTheDocument();
    expect(within(form).getByText('We are not there')).toBeInTheDocument();
    expect(within(form).getByLabelText(/What is the work/)).toHaveValue('Call us');
    expect(within(form).getByRole('button', { name: /Cook/ })).toBeInTheDocument();
    await pick(/Kind of work/, 'Other work');
    expect(within(form).queryByLabelText(/Roles/)).toBeNull();
    await userEvent.clear(within(form).getByLabelText(/What is the work/));
    await userEvent.type(within(form).getByLabelText(/What is the work/), 'Cook for us');
    await press('Send the change');
    await waitFor(() => expect(api.to(`PUT ${at}/p1`)).toHaveLength(1));
    expect(api.to(`PUT ${at}/p1`)[0]!.body).toEqual({ gig: { ...gig, title: 'Cook for us', category: 'other', roles: [], budget: null } });
    expect(await screen.findByRole('heading', { name: 'Shoot our fair' })).toBeInTheDocument();
  });

  it('closes, opens again and deletes', async () => {
    const bare: Gig = { ...gig, description: '', category: 'gone', workStart: '2020-01-01', workEnd: '', budget: null };
    const no = { status: 422, body: { error: 'Try again in a moment.' } };
    const { api } = open(desk([post({ gig: bare })]), '', { [`POST ${at}/p1/close`]: no, [`POST ${at}/p1/reopen`]: post(), [`DELETE ${at}/p1`]: { deleted: false } });
    await press('Shoot our fair');
    expect(await screen.findByText(/Its last day is over/)).toBeInTheDocument();
    expect(screen.getByText('To agree on')).toBeInTheDocument();
    expect(screen.getByText('gone')).toBeInTheDocument();
    const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    for (const [button, then] of [['Close', 'Cancel'], ['Close', 'Close it'], ['Delete', 'Cancel'], ['Delete', 'Delete it']] as const) {
      await press(button);
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: then }));
      await gone();
    }
    expect(await screen.findByText('Try again in a moment.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/p1/close`)).toHaveLength(1);
    await waitFor(() => expect(api.to(`DELETE ${at}/p1`)).toHaveLength(1));
    api.set(`GET ${at}`, desk([post({ status: 'closed' })]));
    await press('All my gigs');
    await press('Shoot our fair');
    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete it' }));
    await press('Open again');
    await waitFor(() => expect(api.to(`POST ${at}/p1/reopen`)).toHaveLength(1));
    api.set(`DELETE ${at}/p1`, { deleted: true });
    api.set(`GET ${at}`, desk([]));
    await press('Delete');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete it' }));
    expect(await screen.findByText('You have not posted a gig yet.')).toBeInTheDocument();
  }, 30_000);

  it('asks for a contact with a reason, and says that it comes by email only', async () => {
    const wish = `POST ${at}/p1/contacts`;
    const { api, page } = open(desk([post({ interests: [asha, ben] })]), '&gig=p1', { [wish]: { status: 422, body: { error: 'Check.', fields: { reason: 'Say more' } } } });
    expect(await screen.findByText(/never shows a phone number or an email address.*by email to gita@rao.test/)).toBeInTheDocument();
    const people = within(screen.getByRole('list', { name: 'Who is interested' }));
    for (const text of ['Baner, Pune · 3 years of experience · Photo', 'Skills: Light, Print', '“I am free”', 'I shoot fairs.', 'Takes work now', 'Busy now', 'New to this work']) expect(people.getByText(text)).toBeInTheDocument();
    expect(people.getByRole('link', { name: 'See their work' })).toHaveAttribute('href', 'https://asha.test');
    await press('Ask for the contact of Asha');
    await press('Cancel');
    await press('Ask for the contact of Asha');
    await press('Send it to my email');
    expect(await screen.findByText('Say why you need it, in a few words.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Why do you need it/), 'To hire her');
    await press('Send it to my email');
    expect(await screen.findByText('Say more')).toBeInTheDocument();
    api.set(wish, post());
    api.set(`GET ${at}`, desk([post({ interests: [{ ...asha, contact: 'sent' }, { ...ben, contact: 'late' }] })]));
    await press('Send it to my email');
    expect(await screen.findByText(/You asked for this contact/)).toBeInTheDocument();
    expect(api.to(wish)[1]!.body).toEqual({ interest: 'i1', reason: 'To hire her' });
    expect(screen.queryByRole('button', { name: 'Ask for the contact of Asha' })).toBeNull();
    expect(screen.getByText(/Look into your emails, or ask again/)).toBeInTheDocument();
    page.unmount();
    const second = open(desk([post({ interests: [{ ...asha, contact: 'done' }, { ...ben, contact: 'refused', problem: 'Go on tomorrow.' }] })]), '&gig=p1');
    expect(await screen.findByText('The contact is on its way to gita@rao.test.')).toBeInTheDocument();
    expect(screen.getByText('The contact was not sent: Go on tomorrow.')).toBeInTheDocument();
    second.page.unmount();
    const third = open(desk([post()]), '&gig=p1');
    expect(await screen.findByText('Nobody is interested yet')).toBeInTheDocument();
    third.page.unmount();
    open(desk([]), '&gig=p9');
    expect(await screen.findByText('This gig is not there any more.')).toBeInTheDocument();
  }, 30_000);

  it('checks the form as the board does', () => {
    const roles = (kind: string) => (kind === 'photo' ? ['Photographer'] : []);
    const check = (more: object) => checkForm(gigSchema(roles), { ...gig, ...more }).errors;
    expect(check({})).toEqual({});
    expect(check({ category: 'other', roles: [] })).toEqual({});
    for (const [more, field] of [
      [{ title: 'ab' }, 'title'], [{ title: 'Call 98765 43210' }, 'title'], [{ description: 'me@acme.com' }, 'description'], [{ place: 'www.acme.com' }, 'place'], [{ roles: [] }, 'roles'],
      [{ roles: Array.from({ length: 11 }, String) }, 'roles'], [{ workStart: '' }, 'workStart'], [{ workEnd: '2099-12-19' }, 'workEnd'], [{ city: '' }, 'city'], [{ budget: '-1' }, 'budget'],
      [{ budgetPer: 'year' }, 'budgetPer'], [{ openings: '1.5' }, 'openings'],
    ] as const) expect(Object.keys(check(more))).toEqual([field]);
    expect(checkForm(reasonSchema, { reason: 'ab' }).errors.reason).toBe('Say why you need it, in a few words.');
  });
});
