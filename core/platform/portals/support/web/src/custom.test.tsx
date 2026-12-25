import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { AlertRules } from './AlertRules.tsx';
import { Callbacks } from './Callbacks.tsx';
import { CannedReplies } from './CannedReplies.tsx';
import { custom, PAGES } from './custom.tsx';
import { Customers } from './Customers.tsx';
import { Dashboard } from './Dashboard.tsx';
import { FaqSubmissions } from './FaqSubmissions.tsx';
import { agent, definition, M, page } from './fixtures.ts';
import { Learn } from './Learn.tsx';
import { LearningInsights } from './LearningInsights.tsx';
import { Learnings } from './Learnings.tsx';
import { LiveChat } from './LiveChat.tsx';
import { MailAutomation } from './MailAutomation.tsx';
import { Playbook } from './Playbook.tsx';
import { Playlists } from './Playlists.tsx';
import { Problems } from './Problems.tsx';
import { Settings } from './Settings.tsx';
import { SosAlerts } from './SosAlerts.tsx';
import { TeamTraining } from './TeamTraining.tsx';
import { Tickets } from './Tickets.tsx';

describe('custom sections', () => {
  it('gives every custom section of portal.json its page', () => {
    expect(PAGES).toEqual({
      dashboard: Dashboard,
      sos: SosAlerts,
      tickets: Tickets,
      callbacks: Callbacks,
      'live-chat': LiveChat,
      problems: Problems,
      customers: Customers,
      playbook: Playbook,
      'canned-replies': CannedReplies,
      'faq-submissions': FaqSubmissions,
      learn: Learn,
      learnings: Learnings,
      playlists: Playlists,
      'team-training': TeamTraining,
      'learning-insights': LearningInsights,
      'mail-automation': MailAutomation,
      'alert-rules': AlertRules,
      settings: Settings,
    });
    expect(Object.keys(custom)).toEqual(Object.keys(PAGES));
    const sections = definition.sections.filter((s) => s.kind === 'custom').map((s) => s.id);
    expect(Object.keys(custom).sort()).toEqual(sections.sort());
  });

  it('shows a waiting urgent alert above every page', async () => {
    mockApi({ [`GET ${M('sos-alerts')}`]: page([record({ name: 'Asha', status: 'open' }, { id: 'a1' })]) });
    const Page = custom.customers!;
    renderPage(<Page title="Customers" />, { session: agent, definition });
    expect(await screen.findByText('Asha needs urgent help.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Customers' })).toBeInTheDocument();
  });
});
