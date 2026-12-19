import { jsonResponse, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useLocation } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { custom, safeRoute, sectionOf } from './custom.tsx';

const dashboard = {
  schema: 1, id: 'dashboard', title: 'Dashboard', state: {},
  root: { type: 'column', children: [
    { type: 'text', text: 'Welcome back, Asha', style: 'title' },
    { type: 'kpi', label: 'Open tickets', value: '2', onClick: [{ type: 'navigate', route: 'ticket/t1' }] },
  ] },
};

/** Shows where the router is, as the address bar does. */
function Address() {
  const { pathname, search } = useLocation();
  return <output aria-label="address">{pathname + search}</output>;
}
const address = () => screen.getByRole('status', { name: 'address' }).textContent;

describe('client screens', () => {
  it('maps routes to their sections and refuses odd routes', () => {
    expect(sectionOf('project/abc')).toBe('projects');
    expect(sectionOf('invoice/1')).toBe('payments');
    expect(sectionOf('payment/1')).toBe('payments');
    expect(sectionOf('ticket/new')).toBe('support');
    expect(sectionOf('insights')).toBe('insights');
    expect(sectionOf('dashboard')).toBe('dashboard');
    expect(safeRoute('ticket/new/p1')).toBe('ticket/new/p1');
    expect(safeRoute('../admin')).toBeNull();
    expect(safeRoute('https://evil')).toBeNull();
    expect(safeRoute(null)).toBeNull();
  });

  it('renders the dashboard screen of the open organization and follows its links', async () => {
    const fetch = vi.fn(async (url: string) => {
      if (url === '/api/o/acme/client/screens/dashboard') return jsonResponse(dashboard);
      if (url.startsWith('/api/o/acme/client/signals')) return new Promise<Response>(() => {});
      return jsonResponse({ error: 'not found' }, 404);
    });
    vi.stubGlobal('fetch', fetch);
    const Dashboard = custom.dashboard!;
    renderPage(<><Dashboard title="Dashboard" /><Address /></>, { session: sessionAs('client', 'owner'), path: '/o/acme/dashboard' });
    expect(await screen.findByRole('heading', { name: 'Welcome back, Asha' })).toBeInTheDocument();
    expect(fetch).toHaveBeenCalledWith('/api/o/acme/client/signals', expect.anything());
    await waitFor(() => expect(document.title).toBe('Dashboard · DashApp Client'));
    await userEvent.click(screen.getByRole('button', { name: /Open tickets/ }));
    expect(address()).toBe('/o/acme/support?r=ticket%2Ft1');
  });

  it('opens a deeper screen from the address, refuses an odd route and goes back', async () => {
    const back = vi.spyOn(window.history, 'back').mockReturnValue();
    const project = { schema: 1, id: 'project-p1', title: 'Shop', state: {}, root: { type: 'column', children: [
      { type: 'text', text: 'Shop', style: 'title' },
      { type: 'button', label: 'Back', onClick: [{ type: 'back' }] },
      { type: 'button', label: 'Odd', onClick: [{ type: 'navigate', route: '../admin' }] },
      { type: 'button', label: 'Invoice', onClick: [{ type: 'navigate', route: 'invoice/i1' }] },
      { type: 'button', label: 'All payments', onClick: [{ type: 'navigate', route: 'payments' }] },
    ] } };
    const fetch = vi.fn(async (url: string) => (url.includes('/signals') ? new Promise<Response>(() => {}) : jsonResponse(project)));
    vi.stubGlobal('fetch', fetch);
    const Projects = custom.projects!;
    const { unmount } = renderPage(<><Projects title="Projects" /><Address /></>, { session: sessionAs('client', 'owner'), path: '/o/acme/projects?r=project%2Fp1' });
    expect(await screen.findByRole('heading', { name: 'Shop' })).toBeInTheDocument();
    expect(fetch).toHaveBeenCalledWith('/api/o/acme/client/screens/project/p1', expect.anything());
    await userEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(back).toHaveBeenCalled();
    await userEvent.click(screen.getByRole('button', { name: 'Odd' }));
    expect(address()).toBe('/o/acme/projects?r=project%2Fp1');
    await userEvent.click(screen.getByRole('button', { name: 'Invoice' }));
    expect(address()).toBe('/o/acme/payments?r=invoice%2Fi1');
    await userEvent.click(await screen.findByRole('button', { name: 'All payments' }));
    expect(address()).toBe('/o/acme/payments');
    unmount();
    const Support = custom.support!;
    renderPage(<Support title="Support" />, { session: sessionAs('client', 'owner'), path: '/o/acme/support?r=//evil' });
    expect(await screen.findByRole('heading', { name: 'Shop' })).toBeInTheDocument();
    expect(fetch).toHaveBeenCalledWith('/api/o/acme/client/screens/support', expect.anything());
  });
});
