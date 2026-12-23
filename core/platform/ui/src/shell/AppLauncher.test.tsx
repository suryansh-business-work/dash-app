import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { renderPage, sampleSessionValue as session } from '../testing.tsx';
import type { SessionApp } from '../types.ts';
import { AppLauncher } from './AppLauncher.tsx';
import { AppTile, hueOf } from './appTile.tsx';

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

  it('colours a tile by its group in light and dark, with a generic icon for an unknown portal', () => {
    expect([hueOf('growth'), hueOf('people'), hueOf('elsewhere')]).toEqual([340, 28, 210]);
    const { container, unmount } = renderPage(<AppTile id="fleet" group="elsewhere" size={50} />);
    const tile = container.querySelector('[aria-hidden="true"]')!;
    expect(getComputedStyle(tile).width).toBe('50px');
    expect(tile.querySelector('svg')).toBeInTheDocument();
    unmount();
    const dark = renderPage(<AppTile id="laundry" group="operations" />, { mode: 'dark' });
    expect(getComputedStyle(dark.container.querySelector('[aria-hidden="true"]')!).width).toBe('40px');
  });
});
