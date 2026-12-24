import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { admin, API, member } from '../fixtures.ts';
import { PartnerPages, type PartnerPagesAnswer, type PartnerRow } from './PartnerPages.tsx';

const LIST = `${API}/partner-pages`;
const SETUP = `${API}/partner-page-setup`;
const row = (more: Partial<PartnerRow> = {}): PartnerRow => ({ partner: 'p1', name: 'Kiran Foods', kinds: ['supplier'], works: true, asked: false, page: null, ...more });
const own = (more = {}) => ({ page: 'g1', site: 's1', title: 'Kiran Foods', path: '/partners/kiran-foods', status: 'draft' as const, url: 'https://acme.com/partners/kiran-foods', changes: false, updatedAt: '2026-12-20T10:00:00Z', ...more });
const answer = (items: PartnerRow[], start: PartnerPagesAnswer['start'] = 'draft'): PartnerPagesAnswer => ({ items, start });
const open = (who = admin) => renderPage(<PartnerPages title="Partner pages" />, { ...who, path: '/o/acme' });

describe('Partner pages', () => {
  it('makes a page with one click and publishes it after asking', async () => {
    const api = mockApi({ [`GET ${LIST}`]: answer([row()]), [`POST ${LIST}`]: {}, [`POST ${API}/documents/pages/g1/publish`]: {} });
    open();
    expect(await screen.findByText('No page')).toBeInTheDocument();
    api.set(`GET ${LIST}`, answer([row({ page: own() })]));
    await userEvent.click(screen.getByRole('button', { name: 'Make a page for Kiran Foods' }));
    expect(await screen.findByText('The page of Kiran Foods is ready as a draft')).toBeInTheDocument();
    expect(api.to(`POST ${LIST}`)[0]!.body).toEqual({ partner: 'p1' });
    expect(await screen.findByRole('link', { name: 'Design the page of Kiran Foods' })).toHaveAttribute('href', '/o/acme/sites?site=s1&tab=pages&doc=g1');
    expect(screen.queryByRole('link', { name: 'Open the page of Kiran Foods' })).not.toBeInTheDocument();

    api.set(`GET ${LIST}`, answer([row({ page: own({ status: 'published' }) })]));
    await userEvent.click(screen.getByRole('button', { name: 'Publish the page of Kiran Foods' }));
    const ask = (await screen.findByText('Publish the page of Kiran Foods?')).closest('[role="dialog"]') as HTMLElement;
    await userEvent.click(within(ask).getByRole('button', { name: 'Publish' }));
    expect(await screen.findByRole('link', { name: 'Open the page of Kiran Foods' })).toHaveAttribute('href', 'https://acme.com/partners/kiran-foods');
    expect(screen.queryByRole('button', { name: 'Publish the page of Kiran Foods' })).not.toBeInTheDocument();
  });

  it('shows who asked, who is not active, and what stops a page', async () => {
    const rows = [
      row({ partner: null, name: 'Asha', kinds: [], asked: true, page: own({ page: 'g2', status: 'published', changes: true }) }),
      row({ works: false }), row({ partner: 'p2', name: 'Lee', page: own({ page: 'g3', status: 'hidden' }) }),
    ];
    mockApi({ [`GET ${LIST}`]: answer(rows, 'published'), [`POST ${LIST}`]: { status: 422, body: { error: 'Make a site first: the page needs one to stand on.' } } });
    open(member);
    expect(await screen.findByText('Asked for it')).toBeInTheDocument();
    expect(screen.getByText('supplier · Not active')).toBeInTheDocument();
    expect(screen.getByText('New draft')).toBeInTheDocument();
    expect(screen.getByText('Taken down')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Settings' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Make a page for Kiran Foods' }));
    expect(await screen.findByText(/Make a site first/)).toBeInTheDocument();
  });

  it('says when a page is public at once', async () => {
    mockApi({ [`GET ${LIST}`]: answer([row()], 'published'), [`POST ${LIST}`]: {} });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Make a page for Kiran Foods' }));
    expect(await screen.findByText('The page of Kiran Foods is public')).toBeInTheDocument();
  });

  it('changes the settings', async () => {
    const setup = { version: 3, site: '', path: '/partners', start: 'draft', partnerAsks: 'off', alertEmail: '' };
    const api = mockApi({ [`GET ${LIST}`]: answer([]), [`GET ${SETUP}`]: { setup, sites: [{ id: 's1', name: 'Acme' }], canEdit: true }, [`PUT ${SETUP}`]: {} });
    open();
    expect(await screen.findByText(/No partners yet/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Settings' }));
    const dialog = await screen.findByRole('dialog');
    const path = within(dialog).getByRole('textbox', { name: /Pages stand below/ });
    await vi.waitFor(() => expect(path).toHaveValue('/partners'));
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'May partners make their own page?' }));
    await userEvent.click(screen.getByRole('option', { name: 'Yes, at once' }));
    fireEvent.change(path, { target: { value: '/' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText(/A path looks like/)).toBeInTheDocument();
    fireEvent.change(path, { target: { value: '/friends' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${SETUP}`)[0]!.body).toEqual({ values: { site: '', path: '/friends', start: 'draft', partnerAsks: 'publish', alertEmail: '' }, version: 3 });
  });

  it('says why the settings do not load', async () => {
    mockApi({ [`GET ${LIST}`]: answer([]), [`GET ${SETUP}`]: { status: 500, body: { error: 'The settings are away' } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
    expect(await screen.findByText('The settings are away')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
