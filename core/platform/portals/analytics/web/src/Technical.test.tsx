import { mockApi } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { API, board, definition, show, tile, window2 } from './fixtures.ts';
import { when } from './format.ts';
import { AnswerTimes, BackgroundJobs, DatabaseUse, ServerKeys, ServerUse, StressTests } from './Technical.tsx';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const SINCE = '2026-11-20T08:00:00Z';

describe('Technical dashboards', () => {
  it('show what was measured, without targets or notes of the organization', async () => {
    const api = mockApi({
      [`GET ${API}/board/server`]: {
        window: window2, since: SINCE,
        board: board([tile('server-cpu', 'Processor, usual', 41.5, 30, 'percent', false)], { table: { title: 'Busiest days', columns: [['Processor, highest', 'percent']], rows: [['2026-12-02', [88]]] } }),
      },
    });
    show(<ServerUse title="Server" />);
    expect(await screen.findByLabelText('Processor, usual')).toHaveTextContent('41.5%');
    expect(screen.getByText((text) => text.startsWith(`Measured since ${when(SINCE)}`))).toBeInTheDocument();
    expect(screen.getByText('88%')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /target/i })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Behind it/ })).not.toBeInTheDocument();
    expect(api.to(`GET ${API}/notes`)).toHaveLength(0);
  });

  it.each([
    ['server', ServerUse], ['database', DatabaseUse], ['answers', AnswerTimes], ['background', BackgroundJobs], ['keys', ServerKeys], ['stress', StressTests],
  ] as const)('read their own area and say when nothing was measured: %s', async (area, Page) => {
    const api = mockApi({ [`GET ${API}/board/${area}`]: { window: window2, since: null, board: board([tile(`${area}-x`, 'Counted', null, null)]) } });
    show(<Page title={area} />);
    expect(await screen.findByText(/^Nothing was measured yet\./)).toBeInTheDocument();
    expect(api.to(`GET ${API}/board/${area}`)).toHaveLength(1);
  });

  it('are in the menu of the platform team only', () => {
    const sections = definition.sections.filter((s) => s.group === 'Platform');
    expect(sections).toHaveLength(6);
    expect(sections.every((s) => s.admin)).toBe(true);
  });
});
