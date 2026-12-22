import { useEffect, useState } from 'react';
import type { Session, SessionOrg } from '../types.ts';
import { portalsToAsk, searchAll, type PortalState, type SearchOptions } from './searchApi.ts';

/** The shortest query that is searched. */
export const MIN_QUERY = 2;

/**
 * What every portal of the organization finds for `query` (already waited for by the caller), as each portal answers.
 * A new query stops the one before it.
 */
export function usePortalSearch(session: Session, org: SessionOrg, query: string, options: SearchOptions = {}) {
  const [states, setStates] = useState<PortalState[]>([]);
  const [loading, setLoading] = useState(false);
  const wanted = query.trim();
  const key = JSON.stringify(options);
  useEffect(() => {
    if (wanted.length < MIN_QUERY) {
      setStates([]);
      setLoading(false);
      return undefined;
    }
    const controller = new AbortController();
    setStates(portalsToAsk(session.apps, org, session.portal.id).map((app) => ({ app, status: 'loading' })));
    setLoading(true);
    void searchAll(session.apps, org, session.portal.id, wanted, JSON.parse(key) as SearchOptions, controller.signal, (state) => {
      setStates((current) => current.map((s) => (s.app.id === state.app.id ? state : s)));
    }).then(() => {
      if (!controller.signal.aborted) setLoading(false);
    });
    return () => controller.abort();
  }, [wanted, session.apps, session.portal.id, org, key]);
  return { states, loading, searched: wanted.length >= MIN_QUERY };
}
