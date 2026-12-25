import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useState, type ReactNode } from 'react';
import { Route, Routes, useLocation } from 'react-router-dom';
import { mockApi, renderPage, sampleSessionValue as session } from '../testing.tsx';
import { waitingPath } from '../api.ts';
import { definition } from '../test/fixtures.ts';
import type { PortalDefinition, Session } from '../types.ts';
import { AppLauncher } from './AppLauncher.tsx';
import { DashAppLogo } from './DashAppLogo.tsx';
import { Footer } from './Footer.tsx';
import { OrgAvatar } from './OrgAvatar.tsx';
import { OrgSwitcher } from './OrgSwitcher.tsx';
import { sectionIcon } from './sectionIcon.tsx';
import { BareShell, Shell, visibleSections } from './Shell.tsx';
import { ThemeToggle } from './ThemeToggle.tsx';
import { UserMenu } from './UserMenu.tsx';

const acme = session.orgs[0]!;
const globex = session.orgs[1]!;
const admin: Session = { ...session, user: { ...session.user, admin: true } };

const grouped: PortalDefinition = {
  ...definition,
  sections: [
    { id: 'overview', label: 'Overview', kind: 'overview' },
    { id: 'deals', label: 'Deals', kind: 'module', module: 'deals', group: 'Sales' },
    { id: 'quotes', label: 'Quotes', kind: 'module', module: 'deals', group: 'Sales' },
    { id: 'members', label: 'Members', kind: 'members', group: 'Settings' },
    { id: 'logs', label: 'Logs', kind: 'events', group: 'Settings', admin: true },
  ],
};

function Where() {
  return <output data-testid="where">{useLocation().pathname}</output>;
}

/** A narrow screen: MUI's breakpoint queries do not match. */
function narrow() {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: false, media: query, onchange: null,
    addListener: () => {}, removeListener: () => {}, addEventListener: () => {}, removeEventListener: () => {}, dispatchEvent: () => false,
  }));
}

afterEach(() => window.localStorage.clear());

describe('visibleSections', () => {
  it('shows members to owners and admins, and admin sections to platform admins', () => {
    const ids = (s: Session, org = acme) => visibleSections(grouped, s, org).map((x) => x.id);
    expect(ids(session)).toEqual(['overview', 'deals', 'quotes', 'members']);
    expect(ids(session, globex)).toEqual(['overview', 'deals', 'quotes']);
    expect(ids(admin, globex)).toEqual(['overview', 'deals', 'quotes', 'members', 'logs']);
  });
});

describe('Shell', () => {
  it('shows the sections beside the page on a wide screen, under their group headings', async () => {
    renderPage(
      <Shell definition={grouped} session={session} org={acme} section="quotes"><p>Body</p><Routes><Route path="*" element={<Where />} /></Routes></Shell>,
      { path: '/o/acme/quotes' },
    );
    const nav = screen.getByRole('navigation', { name: 'Sections' });
    expect(within(nav).getByText('Sales')).toBeInTheDocument();
    expect(within(nav).getByText('Settings')).toBeInTheDocument();
    expect(within(nav).getAllByText(/^(Sales|Settings)$/)).toHaveLength(2);
    expect(within(nav).getByRole('link', { name: 'Quotes' })).toHaveAttribute('aria-current', 'page');
    expect(within(nav).getByRole('link', { name: 'Overview' })).toHaveAttribute('href', '/o/acme');
    expect(within(nav).queryByText('Logs')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open navigation' })).not.toBeInTheDocument();
    expect(screen.getByText('Body')).toBeInTheDocument();
    expect(screen.getByText('AC')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open apps' })).toBeInTheDocument();
    await userEvent.click(within(nav).getByRole('link', { name: 'Deals' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/o/acme/deals');
  });

  it('puts the sections in a drawer on a narrow screen', async () => {
    narrow();
    renderPage(<Shell definition={grouped} session={session} org={acme} section="overview"><p>Body</p></Shell>);
    expect(screen.queryByRole('navigation', { name: 'Sections' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Open navigation' }));
    const nav = await screen.findByRole('navigation', { name: 'Sections' });
    expect(screen.getByText('CRM', { selector: 'h6' })).toBeInTheDocument();
    await userEvent.click(within(nav).getByRole('link', { name: 'Deals' }));
    await waitFor(() => expect(screen.queryByRole('navigation', { name: 'Sections' })).not.toBeInTheDocument());

    await userEvent.click(screen.getByRole('button', { name: 'Open navigation' }));
    await screen.findByRole('navigation', { name: 'Sections' });
    fireEvent.keyDown(screen.getByRole('presentation'), { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('navigation', { name: 'Sections' })).not.toBeInTheDocument());
  });

  it('keeps the header and footer in place: only the page and the menu scroll', () => {
    renderPage(<Shell definition={grouped} session={session} org={acme} section="overview"><p>Body</p></Shell>);
    const main = screen.getByRole('main');
    expect(getComputedStyle(main).overflowY).toBe('auto');
    const frame = main.parentElement!.parentElement!;
    expect(getComputedStyle(frame).overflow).toBe('hidden');
    const skip = screen.getByRole('link', { name: 'Skip to content' });
    expect(frame.firstElementChild).toBe(skip);
    expect(skip.nextElementSibling).toBe(screen.getByRole('banner'));
    expect(frame.lastElementChild).toBe(screen.getByRole('contentinfo'));
    expect(getComputedStyle(screen.getByRole('contentinfo')).flexShrink).toBe('0');
  });

  it('starts with a link that skips the header and the menu', async () => {
    renderPage(<Shell definition={grouped} session={session} org={acme} section="overview"><p>Body</p></Shell>);
    await userEvent.tab();
    expect(screen.getByRole('link', { name: 'Skip to content' })).toHaveFocus();
    await userEvent.keyboard('{Enter}');
    expect(screen.getByRole('main')).toHaveFocus();
  });

  it('makes a long page with nothing to tab to a tab stop, so the arrow keys scroll it', () => {
    vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(900);
    const page = (body: ReactNode) => <Shell definition={grouped} session={session} org={acme} section="overview">{body}</Shell>;
    const { unmount } = renderPage(page(<p>Body</p>));
    expect(screen.getByRole('main')).toHaveAttribute('tabindex', '0');
    unmount();
    renderPage(page(<a href="/more">More</a>));
    expect(screen.getByRole('main')).toHaveAttribute('tabindex', '-1');
  });

  it('filters the menu by a search and says when nothing matches', async () => {
    renderPage(<Shell definition={grouped} session={session} org={acme} section="overview"><p>Body</p></Shell>);
    const nav = screen.getByRole('navigation', { name: 'Sections' });
    await userEvent.type(screen.getByRole('textbox', { name: 'Search menu' }), 'quo');
    expect(within(nav).getByRole('link', { name: 'Quotes' })).toBeInTheDocument();
    expect(within(nav).queryByRole('link', { name: 'Deals' })).not.toBeInTheDocument();
    expect(within(nav).queryByRole('link', { name: 'Overview' })).not.toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: 'Search menu' }), 'zzz');
    expect(within(nav).getByText(/Nothing matches/)).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Search menu' }), { key: 'Escape' });
    expect(within(nav).getByRole('link', { name: 'Deals' })).toBeInTheDocument();
  });

  it('closes and opens a group, keeping the current page visible, and remembers it', async () => {
    const { unmount } = renderPage(<Shell definition={grouped} session={session} org={acme} section="quotes"><p>Body</p></Shell>);
    const nav = screen.getByRole('navigation', { name: 'Sections' });
    const sales = within(nav).getByRole('button', { name: 'Sales' });
    expect(sales).toHaveAttribute('aria-expanded', 'true');
    await userEvent.click(sales);
    expect(sales).toHaveAttribute('aria-expanded', 'false');
    expect(within(nav).queryByRole('link', { name: 'Deals' })).not.toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'Quotes' })).toBeInTheDocument();
    unmount();

    renderPage(<Shell definition={grouped} session={session} org={acme} section="overview"><p>Body</p></Shell>);
    const again = screen.getByRole('navigation', { name: 'Sections' });
    expect(within(again).queryByRole('link', { name: 'Quotes' })).not.toBeInTheDocument();
    await userEvent.click(within(again).getByRole('button', { name: 'Sales' }));
    expect(within(again).getByRole('link', { name: 'Quotes' })).toBeInTheDocument();
  });

  it('collapses to icons with labels on the links, and expands again from the search button', async () => {
    renderPage(<Shell definition={grouped} session={session} org={acme} section="deals"><p>Body</p></Shell>);
    await userEvent.click(screen.getByRole('button', { name: 'Collapse menu to icons' }));
    const nav = screen.getByRole('navigation', { name: 'Sections' });
    expect(screen.queryByRole('textbox', { name: 'Search menu' })).not.toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'Deals' })).toHaveAttribute('aria-current', 'page');
    expect(within(nav).queryByText('Deals')).not.toBeInTheDocument();
    expect(window.localStorage.getItem('dashapp.nav.mode')).toBe('"icon"');

    await userEvent.click(screen.getByRole('button', { name: 'Search menu' }));
    expect(screen.getByRole('textbox', { name: 'Search menu' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Collapse menu to icons' })).toBeInTheDocument();
  });

  it('says how much waits on a page, also as icons, and asks again when another page opens', async () => {
    const counted: PortalDefinition = {
      ...grouped, sections: grouped.sections.map((s) => (s.id === 'deals' || s.id === 'quotes' ? { ...s, waiting: 'open' } : s)),
    };
    let deals = 3;
    const asked = `GET ${waitingPath('acme').split('?')[0]}`;
    const api = mockApi({ [asked]: () => ({ deals }) });
    function Pages() {
      const [section, setSection] = useState('overview');
      return <Shell definition={counted} session={session} org={acme} section={section}><button onClick={() => setSection('deals')}>Next page</button></Shell>;
    }
    renderPage(<Pages />);
    const link = await screen.findByRole('link', { name: 'Deals 3 waiting' });
    expect(link).toHaveTextContent('Deals33 waiting');
    expect(screen.getByRole('link', { name: 'Quotes' })).toBeInTheDocument();
    deals = 1200;
    await userEvent.click(screen.getByRole('button', { name: 'Next page' }));
    expect(await screen.findByRole('link', { name: 'Deals 1200 waiting' })).toHaveTextContent('999+');
    expect(api.to(asked)).toHaveLength(2);
    await userEvent.click(screen.getByRole('button', { name: 'Collapse menu to icons' }));
    expect(screen.getByRole('link', { name: 'Deals 1200 waiting' })).toHaveTextContent('99+');
  });

  it('starts in the saved icon mode and ignores a broken saved value', () => {
    window.localStorage.setItem('dashapp.nav.mode', '"icon"');
    const { unmount } = renderPage(<Shell definition={grouped} session={session} org={acme} section="overview"><p>Body</p></Shell>);
    expect(screen.getByRole('button', { name: 'Expand menu' })).toBeInTheDocument();
    unmount();
    window.localStorage.setItem('dashapp.nav.mode', '{oops');
    renderPage(<Shell definition={grouped} session={session} org={acme} section="overview"><p>Body</p></Shell>);
    expect(screen.getByRole('button', { name: 'Collapse menu to icons' })).toBeInTheDocument();
  });

  it('expands from icon mode back to the full menu with its button', () => {
    window.localStorage.setItem('dashapp.nav.mode', '"icon"');
    renderPage(<Shell definition={grouped} session={session} org={acme} section="overview"><p>Body</p></Shell>);
    fireEvent.click(screen.getByRole('button', { name: 'Expand menu' }));
    expect(screen.getByRole('button', { name: 'Collapse menu to icons' })).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Search menu' })).toBeInTheDocument();
    expect(window.localStorage.getItem('dashapp.nav.mode')).toBe('"full"');
  });
});

describe('sectionIcon', () => {
  it('picks an icon from words in the id, then from the kind', () => {
    expect(sectionIcon({ id: 'mailboxes', kind: 'module' })).not.toBe(sectionIcon({ id: 'agents', kind: 'module' }));
    expect(sectionIcon({ id: 'blog', kind: 'module' })).toBe(sectionIcon({ id: 'articles', kind: 'module' }));
    expect(sectionIcon({ id: 'reports', kind: 'custom' })).toBe(sectionIcon({ id: 'insights', kind: 'custom' }));
    expect(sectionIcon({ id: 'zzz', kind: 'members' })).toBe(sectionIcon({ id: 'people', kind: 'custom' }));
    expect(sectionIcon({ id: 'home', kind: 'overview' })).toBe(sectionIcon({ id: 'dashboard', kind: 'custom' }));
  });
});

describe('BareShell', () => {
  it('has a header without an organization when signed in', () => {
    renderPage(<BareShell session={session} portalName="CRM"><p>Message</p></BareShell>);
    expect(screen.getByRole('button', { name: 'Organizations' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open apps' })).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'dashapp.cloud website' })).toHaveAttribute('href', 'https://dashapp.cloud/');
  });

  it('has only the footer, linking to the default website, without a session', () => {
    renderPage(<BareShell session={null} portalName="CRM"><p>Message</p></BareShell>);
    expect(screen.queryByRole('banner')).not.toBeInTheDocument();
    expect(screen.getByText('Message')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'dashapp.cloud website' })).toHaveAttribute('href', 'https://dashapp.cloud/');
  });
});

describe('Footer and logo', () => {
  it('links to the given website', () => {
    renderPage(<Footer website="https://example.dashapp.cloud/" />);
    expect(screen.getByRole('link', { name: 'dashapp.cloud website' })).toHaveAttribute('href', 'https://example.dashapp.cloud/');
    expect(screen.getByRole('img', { name: 'dashapp.cloud' })).toHaveAttribute('height', '14');
  });

  it('draws the logo 16px high by default', () => {
    renderPage(<DashAppLogo />);
    const logo = screen.getByRole('img', { name: 'dashapp.cloud' });
    expect(logo).toHaveAttribute('height', '16');
    expect(Number(logo.getAttribute('width'))).toBeCloseTo((16 * 340) / 48);
  });
});

describe('AppLauncher', () => {
  it('lists the organization’s portals by group and marks the current one', async () => {
    renderPage(<AppLauncher apps={session.apps} org={acme} currentId="hr" />);
    await userEvent.click(screen.getByRole('button', { name: 'Open apps' }));
    const nav = await screen.findByRole('navigation', { name: 'Apps' });
    expect(within(nav).getByRole('heading', { name: 'Growth' })).toBeInTheDocument();
    expect(within(nav).getByRole('heading', { name: 'People' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'HR' })).toHaveAttribute('aria-current', 'page');
    expect(within(nav).getByRole('link', { name: 'CRM' })).not.toHaveAttribute('aria-current');
    expect(within(nav).getByRole('link', { name: 'CRM' })).toHaveAttribute('href', 'https://crm.dashapp.cloud/o/acme');
    expect(within(nav).queryByRole('link', { name: 'Finance' })).not.toBeInTheDocument();
    fireEvent.keyDown(nav, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('navigation', { name: 'Apps' })).not.toBeInTheDocument());
  });

  it('groups several portals together and says when there are none', async () => {
    const both = { ...acme, portals: ['crm', 'hr'] };
    const apps = [...session.apps, { id: 'hr2', name: 'Payroll', group: 'people', summary: 'Pay', url: 'https://pay.dashapp.cloud/' }];
    const { unmount } = renderPage(<AppLauncher apps={apps} org={{ ...both, portals: ['hr', 'hr2'] }} currentId="crm" />);
    await userEvent.click(screen.getByRole('button', { name: 'Open apps' }));
    const nav = await screen.findByRole('navigation', { name: 'Apps' });
    expect(within(nav).getAllByRole('heading')).toHaveLength(1);
    expect(within(nav).getByRole('link', { name: 'Payroll' })).toHaveAttribute('href', 'https://pay.dashapp.cloud/o/acme');
    unmount();

    renderPage(<AppLauncher apps={session.apps} org={{ ...acme, portals: [] }} currentId="crm" />);
    await userEvent.click(screen.getByRole('button', { name: 'Open apps' }));
    expect(await screen.findByText('No other apps in Acme Corp.')).toBeInTheDocument();
  });
});

describe('OrgAvatar', () => {
  it('shows the logo, and the initials when it fails to load', () => {
    renderPage(<OrgAvatar org={globex} />);
    const img = screen.getByRole('img', { name: 'Globex logo' });
    expect(img).toHaveAttribute('src', '/api/orgs/globex/logo?v=1');
    fireEvent.error(img);
    expect(screen.queryByRole('img', { name: 'Globex logo' })).not.toBeInTheDocument();
    expect(screen.getByText('GL')).toBeInTheDocument();
  });

  it('shows the initials without a logo', () => {
    renderPage(<OrgAvatar org={acme} />);
    expect(screen.getByText('AC')).toBeInTheDocument();
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
  });
});

describe('OrgSwitcher', () => {
  it('stays put when the current organization is picked, and says when nothing matches', async () => {
    renderPage(<><OrgSwitcher orgs={session.orgs} current={acme} section="deals">Acme Corp</OrgSwitcher><Routes><Route path="*" element={<Where />} /></Routes></>, { path: '/o/acme/deals' });
    await userEvent.click(screen.getByRole('button', { name: 'Acme Corp' }));
    const list = screen.getByRole('list', { name: 'Organizations' });
    expect(within(list).getAllByRole('button')[0]).toHaveClass('Mui-selected');
    await userEvent.click(within(list).getByText('Acme Corp'));
    expect(screen.getByTestId('where')).toHaveTextContent('/o/acme/deals');
    await waitFor(() => expect(screen.queryByRole('list', { name: 'Organizations' })).not.toBeInTheDocument());

    await userEvent.click(screen.getByRole('button', { name: 'Acme Corp' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Search organizations' }), 'umbrella');
    expect(screen.getByText('No organization matches.')).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Search organizations' }), { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('textbox', { name: 'Search organizations' })).not.toBeInTheDocument());
  });

  it('offers a choice when no organization is open', async () => {
    renderPage(<><OrgSwitcher orgs={session.orgs} current={null} /><Routes><Route path="*" element={<Where />} /></Routes></>, { path: '/o/umbrella' });
    const button = screen.getByRole('button', { name: 'Choose an organization' });
    expect(button).toHaveTextContent('Choose an organization');
    await userEvent.click(button);
    await userEvent.click(screen.getByText('Globex'));
    expect(screen.getByTestId('where')).toHaveTextContent(/^\/o\/globex$/);
  });
});

describe('ThemeToggle', () => {
  it('shows the device mode while on System and switches to a fixed mode', async () => {
    renderPage(<ThemeToggle />, { mode: 'system' });
    await userEvent.click(screen.getByRole('button', { name: 'Theme: System (light)' }));
    expect(screen.getByRole('menuitemradio', { name: 'System' })).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByRole('menuitemradio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'false');
    await userEvent.click(screen.getByRole('menuitemradio', { name: 'Dark' }));
    expect(screen.getByRole('button', { name: 'Theme: Dark' })).toBeInTheDocument();
    expect(document.documentElement).toHaveAttribute('data-theme', 'dark');
    expect(window.localStorage.getItem('theme')).toBe('dark');

    await userEvent.click(screen.getByRole('button', { name: 'Theme: Dark' }));
    expect(screen.getByRole('button', { name: 'Theme: Dark', hidden: true })).toHaveAttribute('aria-expanded', 'true');
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
  });

  it('shows the light choice', () => {
    renderPage(<ThemeToggle />, { mode: 'light' });
    expect(screen.getByRole('button', { name: 'Theme: Light' })).toHaveAttribute('aria-expanded', 'false');
  });
});

describe('UserMenu', () => {
  it('shows who is signed in and how to sign out', async () => {
    renderPage(<UserMenu session={session} />);
    await userEvent.click(screen.getByRole('button', { name: 'AR, Account: Asha Rao' }));
    const menu = screen.getByRole('menu');
    expect(within(menu).getByText('asha@acme.com')).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: 'Your profile' })).toHaveAttribute('href', 'https://app.dashapp.cloud/profile');
    expect(within(menu).getByRole('menuitem', { name: 'Sign out' })).toHaveAttribute('href', 'https://app.dashapp.cloud/logout');
    expect(within(menu).queryByRole('menuitem', { name: 'Super-admin' })).not.toBeInTheDocument();
    fireEvent.keyDown(menu, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
  });

  it('links platform admins to the super-admin, and names people without a name by email', async () => {
    renderPage(<UserMenu session={{ ...admin, user: { ...admin.user, name: '' } }} />);
    await userEvent.click(screen.getByRole('button', { name: /, Account: asha@acme.com$/ }));
    expect(screen.getByRole('menuitem', { name: 'Super-admin' })).toHaveAttribute('href', 'https://app.dashapp.cloud/');
  });

  it('calls an unnamed super-admin "Super-admin"', async () => {
    renderPage(<UserMenu session={{ ...admin, superadmin: { name: '', url: '/admin' } }} />);
    await userEvent.click(screen.getByRole('button', { name: 'AR, Account: Asha Rao' }));
    expect(screen.getByRole('menuitem', { name: 'Super-admin' })).toHaveAttribute('href', '/admin');
  });
});
