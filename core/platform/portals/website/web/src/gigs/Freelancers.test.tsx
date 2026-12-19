import { checkForm, mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, admin, member } from '../fixtures.ts';
import { Freelancers } from './Freelancers.tsx';
import { GigSettings } from './GigSettings.tsx';
import { NO_CONTACT, setupSchema } from './model.ts';
import { asha, old, om, photo, setup } from './samples.ts';

vi.setConfig({ testTimeout: 30_000 });

const GET = `GET ${API}/freelancers`;
const directory = (items = [{ ...asha, interests: 1 }, { ...om, interests: 2 }], extra = {}) => ({
  items, total: items.length, page: 1, pageSize: 25, cities: ['Goa', 'Pune'], categories: [photo], canReveal: true, canManage: true, ...extra,
});
const open = (who = admin) => renderPage(<Freelancers title="Freelancers" />, who);
const pick = async (label: string, option: string) => {
  await userEvent.click(screen.getByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const menu = async (name: string, item: string) => {
  await userEvent.click(await screen.findByRole('button', { name: `${name} actions` }));
  await userEvent.click(await screen.findByRole('menuitem', { name: item }));
};
const idle = () => vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('Freelancers', () => {
  it('filters and pages the directory on the server', async () => {
    const api = mockApi({ [GET]: directory(undefined, { total: 60 }) });
    open();
    expect(await screen.findByText('60 freelancers')).toBeInTheDocument();
    expect(screen.getByText('Joined 1 Dec 2026 · interested in 1 gig')).toBeInTheDocument();
    const last = () => Object.fromEntries(api.to(GET).at(-1)!.query);
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await vi.waitFor(() => expect(last()).toEqual({ page: '2' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Search' }), 'drone');
    await pick('Category', 'Photo');
    await pick('City', 'Pune');
    await userEvent.click(screen.getByLabelText('Takes work now'));
    await vi.waitFor(() => expect(last()).toEqual({ q: 'drone', category: 'photo', city: 'Pune', available: 'true', page: '1' }));
    api.set(GET, directory([]));
    await userEvent.click(screen.getByLabelText('Takes work now'));
    expect(await screen.findByText('Nobody matches these filters.')).toBeInTheDocument();
  });

  it('shows a contact, blocks, lets back in and deletes', async () => {
    const api = mockApi({ [GET]: directory(), [`POST ${API}/freelancers/f1/block`]: {}, [`POST ${API}/freelancers/f2/block`]: {}, [`DELETE ${API}/freelancers/f1`]: {}, [`DELETE ${API}/freelancers/f2`]: { status: 500, body: { error: 'Not now' } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Show the contact of Asha Rao' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await idle();
    await menu('Asha Rao', 'Block');
    await userEvent.click(await screen.findByRole('button', { name: 'Block' }));
    expect(await screen.findByText('Asha Rao is blocked')).toBeInTheDocument();
    expect(api.to(`POST ${API}/freelancers/f1/block`)[0]!.body).toEqual({ blocked: true });
    await idle();
    await menu('Om Das', 'Let them back in');
    await vi.waitFor(() => expect(api.to(`POST ${API}/freelancers/f2/block`)[0]?.body).toEqual({ blocked: false }));
    await menu('Om Das', 'Delete the profile');
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    await idle();
    await menu('Asha Rao', 'Block');
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await idle();
    expect(api.to(`POST ${API}/freelancers/f1/block`)).toHaveLength(1);
    await menu('Asha Rao', 'Delete the profile');
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('The profile of Asha Rao is deleted')).toBeInTheDocument();
  });

  it('shows owners and admins who looked at contacts', async () => {
    const view = { id: 'v1', by: 'meera@acme.com', kind: 'freelancer', name: 'Asha Rao', reason: 'To call her', gigTitle: 'Shoot our fair', at: '2026-12-02T10:00:00Z' };
    const api = mockApi({ [GET]: directory([]), [`GET ${API}/gig-contacts`]: { items: [view, { ...view, id: 'v2', gigTitle: '' }] } });
    open();
    expect(await screen.findByText(/Nobody joined yet/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Who looked at contacts' }));
    expect(await screen.findByText('meera@acme.com looked at Asha Rao for Shoot our fair')).toBeInTheDocument();
    expect(screen.getByText('meera@acme.com looked at Asha Rao')).toBeInTheDocument();
    expect(screen.getAllByText('2 Dec 2026 · To call her')).toHaveLength(2);
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await idle();
    api.set(`GET ${API}/gig-contacts`, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Who looked at contacts' }));
    expect(await screen.findByText('Nobody looked at a contact yet.')).toBeInTheDocument();
  });

  it('gives a member the list only', async () => {
    mockApi({ [GET]: directory([{ ...asha, interests: 0 }], { canReveal: false, canManage: false }) });
    open(member);
    expect(await screen.findByText('Asha Rao')).toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });
});

describe('Gig settings', () => {
  const SETUP = `GET ${API}/gig-setup`;
  const PUT = `PUT ${API}/gig-setup`;
  const answer = (extra = {}) => ({ setup: { ...setup, categories: [photo, old], ...extra }, canEdit: true, boardUrl: 'https://website.test/gigs/acme' });
  const settings = (who = admin) => renderPage(<GigSettings title="Gig settings" />, who);

  it('checks the list of categories', () => {
    const { standardConsent: _, version: __, ...good } = setup;
    expect(checkForm(setupSchema, good).errors).toEqual({});
    const wrong = { ...good, intro: 'See www.acme.com', categories: [{ ...photo, name: '' }, { ...photo, roles: ['x'.repeat(41)] }, { ...photo, name: 'PHOTO' }] };
    expect(checkForm(setupSchema, wrong).errors).toEqual({
      intro: NO_CONTACT, 'categories.0.name': 'Name it', 'categories.1.roles': 'Use 40 characters or fewer for a role', categories: 'Two categories have the same name',
    });
  });

  it('adds a category with its roles', async () => {
    const api = mockApi({ [SETUP]: answer(), [PUT]: {} });
    settings();
    expect(await screen.findByLabelText('Board link')).toHaveValue('https://website.test/gigs/acme');
    await userEvent.click(screen.getByRole('button', { name: 'Add a category' }));
    expect(screen.getByText('Category 3')).toBeInTheDocument();
    await userEvent.type(screen.getAllByRole('textbox', { name: /^Name/ })[2]!, 'Food');
    await userEvent.type(screen.getAllByRole('combobox', { name: /^Roles/ })[2]!, 'Cook{Enter}');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    const body = api.to(PUT)[0]!.body as { version: number; values: { categories: unknown[]; standardConsent?: string } };
    expect(body.version).toBe(3);
    expect(body.values.categories[2]).toEqual({ id: '', name: 'Food', description: '', roles: ['Cook'], active: true });
    expect(body.values.standardConsent).toBeUndefined();
  });

  it('says why a category cannot go', async () => {
    mockApi({ [SETUP]: answer({ open: false }), [PUT]: { status: 422, body: { error: '“Photo” is used by a gig or a freelancer.' } } });
    settings();
    await userEvent.click(await screen.findByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText(/“Photo” is used/)).toBeInTheDocument();
    expect(screen.queryByLabelText('Board link')).not.toBeInTheDocument();
  });

  it('only owners and admins change them', async () => {
    mockApi({ [SETUP]: { ...answer(), canEdit: false } });
    settings(member);
    expect(await screen.findByText(/Only the organization’s owners and admins/)).toBeInTheDocument();
    expect(within(document.body).queryByRole('button', { name: 'Save settings' })).not.toBeInTheDocument();
  });
});
