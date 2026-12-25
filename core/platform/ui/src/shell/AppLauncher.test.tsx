import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { renderPage, sampleSessionValue as session } from '../testing.tsx';
import type { SessionApp } from '../types.ts';
import { AppLauncher } from './AppLauncher.tsx';
import { AppIcon, iconParts } from './appIcon.tsx';

const acme = session.orgs[0]!;

/** Ten portals of three groups, one with an id the launcher has no picture for. */
const many: SessionApp[] = [
  ['crm', 'CRM', 'growth', 'Contacts and deals'], ['marketing', 'Marketing', 'growth', 'Campaigns'],
  ['laundry', 'Laundry', 'operations', 'Ironing and dry cleaning'], ['finance', 'Finance', 'operations', 'Invoices'],
  ['realstate', 'Real estate', 'operations', 'Projects and units'], ['hr', 'HR', 'people', 'People and payroll'],
  ['tracker', 'Tracker', 'people', 'Hours'], ['employee', 'Employee', 'people', 'Self service'],
  ['support', 'Support', 'operations', 'Tickets'], ['fleet', 'Fleet', 'operations', 'Vehicles'],
].map(([id, name, group, summary]) => ({ id: id!, name: name!, group: group!, summary: summary!, url: `https://${id}.dashapp.cloud` }));
const org = { ...acme, portals: many.map((a) => a.id) };

describe('AppLauncher tiles', () => {
  it('shows every portal as a tile with its icon and finds them by name or purpose', async () => {
    renderPage(<AppLauncher apps={many} org={org} currentId="laundry" />);
    await userEvent.click(screen.getByRole('button', { name: 'Open apps' }));
    const nav = await screen.findByRole('navigation', { name: 'Apps' });
    expect(within(nav).getAllByRole('link')).toHaveLength(10);
    expect(within(nav).getByRole('link', { name: 'Laundry' })).toHaveAttribute('aria-current', 'page');
    const find = screen.getByRole('textbox', { name: 'Find an app' });
    expect(find).toHaveFocus();

    await userEvent.type(find, 'dry clean');
    expect(within(nav).getAllByRole('link').map((l) => l.textContent)).toEqual(['Laundry']);
    expect(within(nav).getAllByRole('heading')).toHaveLength(1);

    await userEvent.clear(find);
    await userEvent.type(find, 'zzz');
    expect(within(nav).queryAllByRole('link')).toHaveLength(0);
    expect(within(nav).getByText('No app matches “zzz”.')).toBeInTheDocument();

    await userEvent.keyboard('{Escape}');
    await userEvent.click(screen.getByRole('button', { name: 'Open apps' }));
    expect(await screen.findByRole('textbox', { name: 'Find an app' })).toHaveValue('');
  });

  it('has no search box for a few portals', async () => {
    renderPage(<AppLauncher apps={session.apps} org={acme} currentId="hr" />);
    await userEvent.click(screen.getByRole('button', { name: 'Open apps' }));
    await screen.findByRole('navigation', { name: 'Apps' });
    expect(screen.queryByRole('textbox', { name: 'Find an app' })).not.toBeInTheDocument();
  });

  it('draws each portal its own dual-tone icon, with real cut-outs and a generic icon for an unknown portal', () => {
    expect(iconParts('unknown')).toBe(iconParts('generic'));
    for (const app of ['admin', 'ai', 'crm', 'laundry', 'pos', 'tracker', 'superadmin', 'customers', 'mobile', 'fleet', 'rider', 'track', 'dine', 'salon', 'inventory']) expect(iconParts(app)).not.toBe(iconParts('generic'));

    const { container, unmount } = renderPage(<AppIcon id="laundry" size={50} />);
    const svg = container.querySelector('svg[aria-hidden="true"]')!;
    expect([svg.getAttribute('width'), svg.getAttribute('viewBox')]).toEqual(['50', '0 0 24 24']);
    expect(svg.querySelectorAll('linearGradient')).toHaveLength(2);
    const masks = [...svg.querySelectorAll('mask')].map((m) => m.id);
    expect(masks.length).toBeGreaterThan(0);
    expect(svg.querySelector(`g[mask="url(#${masks[0]})"]`)).toBeInTheDocument();
    unmount();

    // Two icons on one page never share gradient or mask ids.
    const two = renderPage(<><AppIcon id="crm" /><AppIcon id="fleet" /></>);
    const ids = [...two.container.querySelectorAll('[id]')].map((el) => el.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(two.container.querySelector('svg')!.getAttribute('width')).toBe('40');
  });
});
