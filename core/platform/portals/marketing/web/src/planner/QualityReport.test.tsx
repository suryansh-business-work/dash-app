import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, owner } from '../fixtures.ts';
import type { QualityFigures } from './api.ts';
import { QualityReport } from './QualityReport.tsx';

const PATH = `GET ${API}/planner/quality`;
const NONE: QualityFigures = { checked: 0, average: null, low: 0, minScore: 70, byParameter: [], byNetwork: [], improveFirst: [], unchecked: 0, checkNext: [] };
const FULL: QualityFigures = {
  checked: 3, average: 61.7, low: 2, minScore: 70, unchecked: 1, checkNext: ['p4'],
  byParameter: [{ name: 'Clear', average: 5.5, posts: 3 }],
  byNetwork: [{ name: 'linkedin', average: 61.7, posts: 1 }],
  improveFirst: [
    { id: 'p1', title: 'Launch', network: 'linkedin', score: 40, scheduledAt: '2999-01-04T04:00:00Z', weakest: { name: 'Clear', reason: 'Too long' } },
    { id: 'p2', title: 'Offer', network: 'x', score: 55, scheduledAt: null, weakest: null },
  ],
};
const open = (routes: Record<string, unknown>) => {
  const api = mockApi(routes);
  const on = { close: vi.fn(), open: vi.fn(), changed: vi.fn() };
  renderPage(<QualityReport onClose={on.close} onOpen={on.open} onChanged={on.changed} />, { definition, session: owner });
  return { api, on };
};
const press = async (name: string) => userEvent.click(await screen.findByRole('button', { name }));

describe('Quality of planned posts', () => {
  it('shows the average, the weak spots and the posts to improve first', async () => {
    const { on } = open({ [PATH]: FULL });
    expect(await screen.findByRole('img', { name: 'Average quality: 62 out of 100' })).toBeInTheDocument();
    expect(screen.getByText('3 posts checked, 2 below the 70 you ask for.')).toBeInTheDocument();
    expect(screen.getByText('Clear: 5.5 of 10, 3 posts')).toBeInTheDocument();
    expect(screen.getByText('LinkedIn: 61.7 of 100, 1 post')).toBeInTheDocument();
    expect(screen.getByText(/Clear: Too long$/)).toBeInTheDocument();
    expect(screen.getByText('X')).toBeInTheDocument();
    await press('Open Launch');
    expect(on.open).toHaveBeenCalledWith('p1');
    await press('Close');
    expect(on.close).toHaveBeenCalled();
  });

  it('checks what still needs it', async () => {
    const { api, on } = open({ [PATH]: FULL, [`POST ${API}/planner/check`]: { done: 1, failed: 0, results: [] } });
    await press('Check 1 now');
    await waitFor(() => expect(on.changed).toHaveBeenCalledTimes(1));
    expect(api.to(`POST ${API}/planner/check`)[0]!.body).toEqual({ ids: ['p4'] });
    api.set(`POST ${API}/planner/check`, { done: 0, failed: 1, results: [{ id: 'p4', ok: false, message: 'Write the text first.' }] });
    await press('Check 1 now');
    expect(await screen.findByText(/Write the text first/)).toBeInTheDocument();
  });

  it('says when nothing was checked, and when it cannot load', async () => {
    const { api } = open({ [PATH]: { status: 500, body: { error: 'Away' } } });
    expect(await screen.findByText('Away')).toBeInTheDocument();
    api.set(PATH, NONE);
    await press('Try again');
    expect(await screen.findByText('No post was checked since its last change.')).toBeInTheDocument();
    expect(screen.queryByText('By network')).toBeNull();
  });
});
