import { useTheme } from '@mui/material/styles';
import { act, render, renderHook, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ColorModeProvider, COOKIE, useColorMode } from './colorMode.tsx';
import { canManage, isAdmin, sectionPath, usePortal } from './context.ts';
import { mockApi, record, renderPage, sampleSessionValue, sessionAs } from './testing.tsx';
import { jsonResponse, session } from './test/fixtures.ts';

afterEach(() => {
  vi.restoreAllMocks();
  document.cookie = `${COOKIE}=; Path=/; Max-Age=0`;
  window.localStorage.clear();
});

function ModeProbe() {
  return <output aria-label="mode">{useTheme().palette.mode}</output>;
}

describe('portal context', () => {
  it('refuses to be used outside an organization page', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    expect(() => renderHook(() => usePortal())).toThrow('usePortal must be used inside an organization page');
  });

  it('gives the page the portal, session and organization', () => {
    function Probe() {
      const { org, session: current, definition } = usePortal();
      return <p>{`${definition.name} for ${current.user.name} in ${org.name}`}</p>;
    }
    renderPage(<Probe />);
    expect(screen.getByText('CRM for Asha Rao in Acme Corp')).toBeInTheDocument();
  });

  it('lets owners, admins and platform admins manage, and builds section paths', () => {
    const org = session.orgs[0]!;
    expect(canManage(session, { ...org, role: 'owner' })).toBe(true);
    expect(canManage(session, { ...org, role: 'member' })).toBe(false);
    expect(canManage(session, { ...org, role: 'manager' })).toBe(true);
    expect(isAdmin(session, { ...org, role: 'manager' })).toBe(false);
    expect(canManage({ ...session, user: { ...session.user, admin: true } }, { ...org, role: 'member' })).toBe(true);
    expect(sectionPath('a b', 'deals')).toBe('/o/a%20b/deals');
    expect(sectionPath('acme', 'overview')).toBe('/o/acme');
  });
});

describe('color mode without a provider or a browser setting', () => {
  it('defaults to light and ignores choices outside a provider', () => {
    const { result } = renderHook(() => useColorMode());
    expect(result.current).toMatchObject({ choice: 'light', mode: 'light' });
    expect(() => result.current.setChoice('dark')).not.toThrow();
    expect(() => result.current.setDensity('compact')).not.toThrow();
    expect(() => result.current.setColorTheme('ocean')).not.toThrow();
  });

  it('works when storage is blocked: System, saved only in the cookie', () => {
    vi.spyOn(window, 'localStorage', 'get').mockImplementation(() => {
      throw new Error('blocked');
    });
    function Pick() {
      const { choice, setChoice } = useColorMode();
      return <button type="button" onClick={() => setChoice(choice === 'dark' ? 'system' : 'dark')}>{choice}</button>;
    }
    render(<ColorModeProvider><Pick /><ModeProbe /></ColorModeProvider>);
    expect(screen.getByRole('button')).toHaveTextContent('system');
    act(() => screen.getByRole('button').click());
    expect(screen.getByLabelText('mode')).toHaveTextContent('dark');
    expect(document.cookie).toContain(`${COOKIE}=dark`);
    act(() => screen.getByRole('button').click());
    expect(document.cookie).toContain(`${COOKIE}=system`);
  });

  it('still saves in the cookie when storage refuses to write', () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('full');
    });
    function Pick() {
      const { setChoice } = useColorMode();
      return <button type="button" onClick={() => setChoice('dark')}>dark</button>;
    }
    render(<ColorModeProvider initial="light"><Pick /><ModeProbe /></ColorModeProvider>);
    act(() => screen.getByRole('button').click());
    expect(screen.getByLabelText('mode')).toHaveTextContent('dark');
    expect(document.cookie).toContain(`${COOKIE}=dark`);
  });

  it('follows the device while the choice is System', () => {
    let listener: ((event: MediaQueryListEvent) => void) | null = null;
    const remove = vi.fn();
    vi.spyOn(window, 'matchMedia').mockImplementation((query: string) => ({
      matches: false, media: query, onchange: null,
      addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
      addEventListener: (_type: string, fn: (event: MediaQueryListEvent) => void) => { listener = fn; },
      removeEventListener: remove,
    }) as unknown as MediaQueryList);
    const { unmount } = render(<ColorModeProvider initial="system"><ModeProbe /></ColorModeProvider>);
    expect(screen.getByLabelText('mode')).toHaveTextContent('light');
    act(() => listener!({ matches: true } as MediaQueryListEvent));
    expect(screen.getByLabelText('mode')).toHaveTextContent('dark');
    unmount();
    expect(remove).toHaveBeenCalledWith('change', listener);
  });

  it('is light for System when the browser cannot tell', () => {
    const original = window.matchMedia;
    Object.defineProperty(window, 'matchMedia', { value: undefined, configurable: true, writable: true });
    try {
      render(<ColorModeProvider initial="system"><ModeProbe /></ColorModeProvider>);
      expect(screen.getByLabelText('mode')).toHaveTextContent('light');
    } finally {
      Object.defineProperty(window, 'matchMedia', { value: original, configurable: true, writable: true });
    }
  });
});

describe('test helpers', () => {
  it('signs in as anyone in the organization "acme"', () => {
    expect(sessionAs('hr')).toMatchObject({
      user: { email: 'asha@acme.com', name: 'Asha Rao', admin: false },
      portal: { id: 'hr', name: 'HR' },
      orgs: [{ slug: 'acme', role: 'admin', portals: ['hr'] }],
    });
    expect(sessionAs('crm', 'member', 'bo@acme.com', true)).toMatchObject({ user: { email: 'bo@acme.com', admin: true }, orgs: [{ role: 'member' }] });
    expect(sampleSessionValue).toBe(session);
  });

  it('answers with bodies, statuses, functions and responses, and 404 for the rest', async () => {
    const api = mockApi({
      'GET /api/a': { n: 1 },
      'POST /api/b': { status: 201, body: { id: 'b' } },
      'DELETE /api/c': { status: 204 },
      'PUT /api/d': (call: { query: URLSearchParams; body: unknown }) => ({ q: call.query.get('q'), body: call.body }),
      'GET /api/e': new Response('plain', { status: 202 }),
    });
    expect(await (await fetch('/api/a')).json()).toEqual({ n: 1 });
    const created = await fetch('/api/b', { method: 'post', body: JSON.stringify({ x: 1 }) });
    expect(created.status).toBe(201);
    expect((await fetch('/api/c', { method: 'DELETE' })).status).toBe(204);
    expect(await (await fetch('/api/d?q=z', { method: 'PUT', body: '{"y":2}' })).json()).toEqual({ q: 'z', body: { y: 2 } });
    expect(await (await fetch('/api/e')).text()).toBe('plain');
    const missing = await fetch('/api/f');
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({ error: 'No mock for GET /api/f' });
    const form = new FormData();
    await fetch('/api/f', { method: 'POST', body: form });
    expect(api.calls.at(-1)?.body).toBe(form);
    expect(api.to('GET /api/f')[0]?.body).toBeNull();
    expect(api.to('POST /api/b')[0]?.body).toEqual({ x: 1 });
    api.set('GET /api/a', { n: 2 });
    expect(await (await fetch('/api/a')).json()).toEqual({ n: 2 });
  });

  it('makes records and JSON responses', async () => {
    expect(record({ name: 'A' }, { id: 'r9' })).toMatchObject({ id: 'r9', values: { name: 'A' }, version: 1 });
    const empty = jsonResponse(null, 204);
    expect(empty.status).toBe(204);
    expect(await empty.text()).toBe('');
  });
});
