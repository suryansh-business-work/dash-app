import { renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { jsonResponse, session } from '../test/fixtures.ts';
import { usePortalSearch } from './usePortalSearch.ts';

const acme = session.orgs[0]!;
const empty = (id: string) => ({ portal: { id, name: id }, query: 'x', pages: [], records: [], modules: [], truncated: false });

afterEach(() => vi.unstubAllGlobals());

describe('usePortalSearch', () => {
  it('stops the search of an old query when a new one is typed, and is done only with the new one', async () => {
    const release: Array<() => void> = [];
    vi.stubGlobal('fetch', vi.fn((input: string) => new Promise<Response>((resolve) => {
      release.push(() => resolve(jsonResponse(empty(String(input).startsWith('/') ? 'crm' : 'hr'))));
    })));
    const { result, rerender } = renderHook(({ q }) => usePortalSearch(session, acme, q), { initialProps: { q: 'blue' } });
    await waitFor(() => expect(release.length).toBe(2));
    rerender({ q: 'blues' });
    await waitFor(() => expect(release.length).toBe(4));
    release.slice(0, 2).forEach((go) => go());
    expect(result.current.loading).toBe(true);
    release.slice(2).forEach((go) => go());
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.states.map((s) => s.status)).toEqual(['done', 'done']);
  });
});
