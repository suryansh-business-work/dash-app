import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { definition, member } from './fixtures.ts';
import { Warmup } from './Warmup.tsx';
import { dashboard, domain, mailbox, plan, W } from './warmupFixtures.ts';

const boss = sessionAs('communications', 'admin', 'boss@acme.com');
const routes = () => ({
  [`GET ${W}/dashboard`]: dashboard(),
  [`GET ${W}/mailboxes`]: { items: [mailbox('a')], most: 100, plan },
  [`GET ${W}/domains`]: { items: [domain('acme.com')] },
  [`GET ${W}/plan`]: plan,
  [`GET ${W}/logs`]: { items: [], total: 0, page: 1, pageSize: 25 },
});

describe('warm-up page', () => {
  it('keeps members out and asks nothing of the server', async () => {
    const api = mockApi(routes());
    renderPage(<Warmup title="Warm-up" />, { definition, session: member });
    expect(await screen.findByText(/Only owners and admins of the organization can use the warm-up/)).toBeInTheDocument();
    expect(screen.queryByRole('tab')).not.toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });

  it('opens on the dashboard and moves between the parts', async () => {
    mockApi(routes());
    renderPage(<Warmup title="Warm-up" />, { definition, session: boss });
    expect(await screen.findByText('Average health')).toBeInTheDocument();
    for (const [tab, text] of [['Mailboxes', 'a@acme.com'], ['Domains', 'Sending domains'], ['Plan', 'Emails on the first day'], ['Log', 'Where it landed']] as const) {
      await userEvent.click(screen.getByRole('tab', { name: tab }));
      expect((await screen.findAllByText(text)).length).toBeGreaterThan(0);
    }
  });
});
