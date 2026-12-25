import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import type { RuleFor } from '../server/account/orgSecurity.ts';
import { api, UNAUTHORIZED_EVENT, type DbStatus, type PublicUser } from './api.ts';
import { setPersonFormats } from './dates.tsx';

/**
 * `admin` is a platform administrator; `partner` an account that only has a partner page; everyone else is an invited
 * member who only sees their organizations. `setup`: an organization waits for this person's second step, and nothing
 * else opens until then.
 */
type AuthState =
  | { status: 'loading' }
  | { status: 'signedOut'; db: DbStatus | null }
  | { status: 'signedIn'; user: PublicUser; admin: boolean; partner: boolean; setup?: RuleFor | undefined };

type AuthContextValue = {
  state: AuthState;
  refresh: () => Promise<void>;
  setUser: (user: PublicUser) => void;
  signOut: () => Promise<void>;
};

const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<AuthState>({ status: 'loading' });

  const refresh = useCallback(async () => {
    try {
      const me = await api<{ user: PublicUser | null; admin?: boolean; partner?: boolean; setup?: RuleFor; db: DbStatus }>('/auth/me');
      setState(me.user ? { status: 'signedIn', user: me.user, admin: me.admin === true, partner: me.partner === true, setup: me.setup } : { status: 'signedOut', db: me.db });
    } catch {
      setState({ status: 'signedOut', db: null });
    }
  }, []);

  useEffect(() => {
    void refresh();
    const onUnauthorized = () => setState({ status: 'signedOut', db: null });
    window.addEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
    return () => window.removeEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
  }, [refresh]);

  // Before the pages below draw: they read the formats while they render.
  setPersonFormats(state.status === 'signedIn' ? state.user.formats : undefined);

  const value = useMemo<AuthContextValue>(() => ({
    state,
    refresh,
    // Profile edits: keep the known role. (Sign-in and sign-up call refresh() to learn the role.)
    setUser: (user) => setState((current) => {
      const known = current.status === 'signedIn' ? current : { admin: false, partner: false };
      return { status: 'signedIn', user, admin: known.admin, partner: known.partner };
    }),
    signOut: async () => {
      await api('/auth/signout', { method: 'POST' }).catch(() => undefined);
      setState({ status: 'signedOut', db: null });
    },
  }), [state, refresh]);

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthContextValue {
  const context = useContext(AuthContext);
  if (!context) throw new Error('useAuth must be used inside AuthProvider');
  return context;
}

/** True for platform administrators (false while loading or signed out). */
export function useIsAdmin(): boolean {
  const { state } = useAuth();
  return state.status === 'signedIn' && state.admin;
}

/** True for an account that belongs to no organization and is a partner of one. */
export function useIsOnlyPartner(): boolean {
  const { state } = useAuth();
  return state.status === 'signedIn' && state.partner;
}

/**
 * Where to go after signing in, from `?next=`: '/sso…' is a server page (full navigation), other same-site paths are
 * SPA routes; anything else (other sites, '//host') is ignored.
 */
export function safeNext(next: string | null): { kind: 'server' | 'spa'; to: string } | null {
  if (!next || !next.startsWith('/') || next.startsWith('//') || next.startsWith('/\\')) return null;
  return { kind: next === '/sso' || next.startsWith('/sso?') ? 'server' : 'spa', to: next };
}
