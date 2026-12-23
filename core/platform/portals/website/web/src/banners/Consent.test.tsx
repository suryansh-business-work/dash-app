import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ConsentOverview } from '../api.ts';
import { API, admin } from '../fixtures.ts';
import { Consent } from './Consent.tsx';

vi.setConfig({ testTimeout: 30_000 });

const none = { answers: 0, acceptAll: 0, rejectAll: 0, custom: 0, analytics: 0, marketing: 0 };
const overview: ConsentOverview = {
  days: 30,
  totals: { answers: 8, acceptAll: 3, rejectAll: 4, custom: 1, analytics: 4, marketing: 3 },
  sites: [
    { id: 's1', version: 2, name: 'Main', key: 'main', enabled: true, policyUrl: '/privacy', cookieDomain: 'acme.com', message: 'We use cookies', totals: { ...none, answers: 8, acceptAll: 3, rejectAll: 4, custom: 1 } },
    { id: 's2', version: 1, name: null, key: 'partners', enabled: false, policyUrl: null, cookieDomain: null, message: null, totals: none },
  ],
  recent: [
    { site: 'main', choice: 'accept-all', analytics: true, marketing: true, at: '2026-12-20T10:30:12.000Z', visitor: 'a1b2c3d4' },
    { site: 'main', choice: 'custom', analytics: true, marketing: false, at: '2026-12-19T09:00:00.000Z', visitor: 'b1b2c3d4' },
    { site: 'main', choice: 'reject-all', analytics: false, marketing: false, at: '2026-12-18T09:00:00.000Z', visitor: 'c1b2c3d4' },
    { site: 'main', choice: 'older', analytics: false, marketing: false, at: '2026-12-17T09:00:00.000Z', visitor: 'd1b2c3d4' },
  ],
};
const GET = `GET ${API}/consent`;
const SAVE = (id: string) => `PUT ${API}/consent/sites/${id}`;
const open = () => renderPage(<Consent />, admin);
const stat = (label: string) => screen.getAllByText(label).find((el) => el.matches('.MuiTypography-caption') && el.nextSibling)!.nextSibling!.textContent;

describe('Visitor choices', () => {
  it('shows what visitors chose and each site', async () => {
    mockApi({ [GET]: overview });
    open();
    await screen.findByText('Latest choices');
    expect(['Answers', 'Accepted all', 'Rejected all', 'Allowed analytics', 'Allowed marketing'].map(stat)).toEqual(['8', '3', '4', '50%', '38%']);
    const main = screen.getByText('Main').closest('tr')!;
    expect(within(main).getByText('/privacy')).toBeInTheDocument();
    expect(within(main).getByText('*.acme.com')).toBeInTheDocument();
    expect(within(main).getByRole('switch', { name: 'Main asks its visitors' })).toBeChecked();
    const other = screen.getByText('partners').closest('tr')!;
    expect(within(other).getByText('This address only')).toBeInTheDocument();
    expect(within(other).getByRole('switch', { name: 'partners asks its visitors' })).not.toBeChecked();
    const recent = screen.getByRole('table', { name: 'Latest choices' });
    expect(within(recent).getByText('2026-12-20 10:30')).toBeInTheDocument();
    for (const word of ['Accepted all', 'Customised', 'Rejected all', 'older']) expect(within(recent).getByText(word)).toBeInTheDocument();
    expect(within(recent).getByText('a1b2c3d4')).toBeInTheDocument();
  });

  it('shows dashes before anyone has answered, and no choices yet', async () => {
    mockApi({ [GET]: { ...overview, totals: none, sites: [overview.sites[1]], recent: [] } });
    open();
    expect(await screen.findByText('No visitor has made a choice yet.')).toBeInTheDocument();
    expect([stat('Allowed analytics'), stat('Allowed marketing')]).toEqual(['–', '–']);
  });

  it('counts over the period that is chosen', async () => {
    const api = mockApi({ [GET]: overview });
    open();
    await screen.findByText('Latest choices');
    await userEvent.click(screen.getByRole('combobox', { name: 'Counted over' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Last 7 days' }));
    await vi.waitFor(() => expect(api.to(GET).at(-1)!.query.get('days')).toBe('7'));
  });

  it('turns the box of a site on or off', async () => {
    const api = mockApi({ [GET]: overview, [SAVE('s1')]: {}, [SAVE('s2')]: {} });
    open();
    await userEvent.click(await screen.findByRole('switch', { name: 'Main asks its visitors' }));
    expect(await screen.findByText('Main no longer asks')).toBeInTheDocument();
    expect(api.to(SAVE('s1'))[0]!.body).toEqual({ enabled: false, policyUrl: '/privacy', cookieDomain: 'acme.com', message: 'We use cookies' });
    await userEvent.click(screen.getByRole('switch', { name: 'partners asks its visitors' }));
    expect(await screen.findByText('partners asks its visitors')).toBeInTheDocument();
    expect(api.to(SAVE('s2'))[0]!.body).toEqual({ enabled: true, policyUrl: '', cookieDomain: '', message: '' });
  });

  it('names a site by its key when it has no name', async () => {
    const unnamed = { ...overview, sites: [{ ...overview.sites[1]!, enabled: true }] };
    mockApi({ [GET]: unnamed, [SAVE('s2')]: {} });
    open();
    await userEvent.click(await screen.findByRole('switch', { name: 'partners asks its visitors' }));
    expect(await screen.findByText('partners no longer asks')).toBeInTheDocument();
  });

  it('says why a switch did not work', async () => {
    mockApi({ [GET]: overview, [SAVE('s1')]: { status: 422, body: { error: 'Use a domain like example.com.' } } });
    open();
    await userEvent.click(await screen.findByRole('switch', { name: 'Main asks its visitors' }));
    expect(await screen.findByText('Use a domain like example.com.')).toBeInTheDocument();
  });

  it('checks the settings of a site before sending them', async () => {
    const api = mockApi({ [GET]: overview, [SAVE('s1')]: {} });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Settings of Main' }));
    const dialog = await screen.findByRole('dialog');
    const policy = within(dialog).getByLabelText('Privacy policy link');
    await userEvent.clear(policy);
    await userEvent.type(policy, 'privacy page');
    const domain = within(dialog).getByLabelText('Share the choice with subdomains of');
    await userEvent.clear(domain);
    await userEvent.type(domain, 'acme');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Use a page of the site like /privacy, or a full web address')).toBeInTheDocument();
    expect(within(dialog).getByText('Use a domain like example.com')).toBeInTheDocument();
    expect(api.to(SAVE('s1'))).toHaveLength(0);
    await userEvent.clear(policy);
    await userEvent.type(policy, '/legal');
    await userEvent.clear(domain);
    await userEvent.type(domain, 'Acme.org');
    await userEvent.clear(within(dialog).getByLabelText('Words above the choices'));
    await userEvent.click(within(dialog).getByRole('switch', { name: 'Ask visitors about cookies and tracking' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(api.to(SAVE('s1'))[0]?.body).toEqual({ enabled: false, policyUrl: '/legal', cookieDomain: 'acme.org', message: '' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('saves a site that had no settings with blanks, and closes without saving', async () => {
    const api = mockApi({ [GET]: overview, [SAVE('s2')]: {} });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Settings of partners' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Settings of partners' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Save' }));
    await vi.waitFor(() => expect(api.to(SAVE('s2'))[0]?.body).toEqual({ enabled: false, policyUrl: '', cookieDomain: '', message: '' }));
  });

  it('says so when there is no site, and when the page cannot load', async () => {
    mockApi({ [GET]: { ...overview, sites: [] } });
    const first = open();
    expect(await screen.findByText('No site yet. Make one under Sites.')).toBeInTheDocument();
    first.unmount();
    mockApi({ [GET]: { status: 500, body: { error: 'Choices are unavailable' } } });
    open();
    expect(await screen.findByText('Choices are unavailable')).toBeInTheDocument();
  });
});
