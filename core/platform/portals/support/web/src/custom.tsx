import type { CustomSections } from '@dashapp/platform-ui';
import { AlertRules } from './AlertRules.tsx';
import { Callbacks } from './Callbacks.tsx';
import { CannedReplies } from './CannedReplies.tsx';
import { ChatDuty } from './ChatDuty.tsx';
import { Customers } from './Customers.tsx';
import { Dashboard } from './Dashboard.tsx';
import { FaqSubmissions } from './FaqSubmissions.tsx';
import { Learn } from './Learn.tsx';
import { LearningInsights } from './LearningInsights.tsx';
import { Learnings } from './Learnings.tsx';
import { LiveChat } from './LiveChat.tsx';
import { MailAutomation } from './MailAutomation.tsx';
import { Playbook } from './Playbook.tsx';
import { Playlists } from './Playlists.tsx';
import { Problems } from './Problems.tsx';
import { Settings } from './Settings.tsx';
import { SosAlerts, SosBanner } from './SosAlerts.tsx';
import { TeamTraining } from './TeamTraining.tsx';
import { Tickets } from './Tickets.tsx';

export const PAGES: CustomSections = {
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
};

/** A page under the banner of the urgent alerts that nobody took yet, and with the new chats of who takes them. */
function withAlerts(Page: CustomSections[string]): CustomSections[string] {
  return function Section(props) {
    return (
      <>
        <SosBanner />
        <ChatDuty />
        <Page {...props} />
      </>
    );
  };
}

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = Object.fromEntries(Object.entries(PAGES).map(([id, Page]) => [id, withAlerts(Page)]));
