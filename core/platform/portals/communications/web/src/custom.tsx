import type { CustomSections } from '@dashapp/platform-ui';
import { CallsDashboard } from './CallsDashboard.tsx';
import { Campaigns } from './Campaigns.tsx';
import { CodeRulesPage } from './Codes.tsx';
import { Compose } from './Compose.tsx';
import { EmailDashboard } from './EmailDashboard.tsx';
import { EmailTemplates } from './EmailTemplates.tsx';
import { Fragments } from './Fragments.tsx';
import { CallEvents, Calls, EmailLogs, OtpLogs, SlackLogs, WhatsappLogs } from './Logs.tsx';
import { MailPreferences } from './MailPreferences.tsx';
import { Mailboxes } from './Mailboxes.tsx';
import { MyMailboxes } from './MyMailboxes.tsx';
import { Notices } from './Notices.tsx';
import { OtpAnalytics } from './OtpAnalytics.tsx';
import { ProviderTemplates } from './ProviderTemplates.tsx';
import { SendingRules } from './SendingRules.tsx';
import { SlackWorkspace } from './SlackWorkspace.tsx';
import { Dashboard, WhatsappDashboard } from './Traffic.tsx';
import { Warmup } from './Warmup.tsx';
import { WhatsappAccounts } from './WhatsappAccounts.tsx';
import { WhatsappScenarios } from './WhatsappScenarios.tsx';
import { WhatsappTemplates } from './WhatsappTemplates.tsx';

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = {
  dashboard: Dashboard,
  compose: Compose,
  campaigns: Campaigns,
  'sending-rules': SendingRules,
  notices: Notices,
  'email-dashboard': EmailDashboard,
  'email-templates': EmailTemplates,
  fragments: Fragments,
  'email-logs': EmailLogs,
  'mail-preferences': MailPreferences,
  mailboxes: Mailboxes,
  'my-mailboxes': MyMailboxes,
  warmup: Warmup,
  'whatsapp-dashboard': WhatsappDashboard,
  'whatsapp-accounts': WhatsappAccounts,
  'whatsapp-templates': WhatsappTemplates,
  'whatsapp-approved': ProviderTemplates,
  'whatsapp-scenarios': WhatsappScenarios,
  'whatsapp-logs': WhatsappLogs,
  slack: SlackWorkspace,
  'slack-logs': SlackLogs,
  'otp-logs': OtpLogs,
  'otp-analytics': OtpAnalytics,
  'code-rules': CodeRulesPage,
  'calls-dashboard': CallsDashboard,
  calls: Calls,
  'call-events': CallEvents,
};
