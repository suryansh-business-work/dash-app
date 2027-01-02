import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { API, definition, member } from '../fixtures.ts';
import { Exports } from './Exports.tsx';
import { job, reel } from './fixtures.ts';

const PATH = `${API}/reels/r1/exports`;
afterEach(() => vi.useRealTimers());

describe('Export, followed by itself', () => {
  it('reads a job again until it ends, then reads the reel again', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const api = mockApi({ [`GET ${PATH}`]: { items: [{ ...job('j1'), status: 'rendering', progress: 40 }] } });
    const reload = vi.fn();
    renderPage(<Exports reel={reel('r1')} locked={false} reload={reload} />, { definition, session: member });
    expect(await screen.findByText('40%')).toBeInTheDocument();
    api.set(`GET ${PATH}`, { items: [{ ...job('j1'), status: 'done', progress: 100 }] });
    await act(() => vi.advanceTimersByTimeAsync(4100));
    await vi.waitFor(() => expect(reload).toHaveBeenCalledTimes(1));
    const asked = api.to(`GET ${PATH}`).length;
    await act(() => vi.advanceTimersByTimeAsync(9000));
    expect(api.to(`GET ${PATH}`)).toHaveLength(asked);
  });
});
