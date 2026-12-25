import { mockApi } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { AppErrors, AutomatedTests, Campaigns, Content, Customers, Forms, Legal, Links, ManualTests, Messages, Money, Payments, Payouts, People, Safety, SocialAccounts, Staff, StoredFiles, Support } from './Departments.tsx';
import { API, board, member, show, tile, window2 } from './fixtures.ts';
import { when } from './format.ts';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const SINCE = '2026-11-20T08:00:00Z';

describe('Departments', () => {
  it('shows a department with since when its numbers are known', async () => {
    mockApi({
      [`GET ${API}/board/support`]: {
        window: window2, since: SINCE,
        board: board([tile('support-first-reply', 'First reply', 45 * 60_000, null, 'duration', false)], {
          table: { title: 'By agent', columns: [['Solved', 'number']], rows: [['max@acme.com', [3]]] },
        }),
      },
      [`GET ${API}/notes`]: { window: window2, notes: [] },
    });
    show(<Support title="Support" />, member);
    expect(await screen.findByLabelText('First reply')).toHaveTextContent('45 min');
    expect(screen.getByText((text) => text.startsWith(`Counted since ${when(SINCE)}`))).toBeInTheDocument();
    expect(screen.getByText('max@acme.com')).toBeInTheDocument();
  });

  it.each([
    ['payments', Payments], ['payouts', Payouts], ['support', Support], ['people', People], ['staff', Staff], ['legal', Legal], ['forms', Forms], ['links', Links],
    ['money', Money], ['customers', Customers], ['messages', Messages], ['campaigns', Campaigns], ['content', Content], ['manual', ManualTests],
    ['automated', AutomatedTests], ['social', SocialAccounts], ['errors', AppErrors], ['safety', Safety], ['files', StoredFiles],
  ] as const)('reads its own area and says when nothing was told: %s', async (area, Page) => {
    const api = mockApi({ [`GET ${API}/board/${area}`]: { window: window2, since: null, board: board([tile(`${area}-x`, 'Counted', 0, null)]) }, [`GET ${API}/notes`]: { window: window2, notes: [] } });
    show(<Page title={area} />);
    expect(await screen.findByText(/^Nothing was told yet\./)).toBeInTheDocument();
    expect(api.to(`GET ${API}/board/${area}`)).toHaveLength(1);
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
  });
});
