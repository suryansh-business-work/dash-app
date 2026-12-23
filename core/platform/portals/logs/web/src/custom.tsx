import type { CustomSections } from '@dashapp/platform-ui';
import { Alerts } from './Alerts.tsx';
import { BlockedRequests } from './Blocked.tsx';
import { CampaignLogs, CampaignRecipients } from './Campaigns.tsx';
import { ErrorLogs, LogsExplorer } from './Explorer.tsx';
import { ErrorGroups, OwnErrors } from './Groups.tsx';
import { Keys } from './Keys.tsx';
import { MessageLogs, PaymentLogs } from './MessageLogs.tsx';
import { Monitoring } from './Monitoring.tsx';
import { Settings } from './Settings.tsx';

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = {
  explorer: LogsExplorer,
  'error-groups': ErrorGroups,
  'error-logs': ErrorLogs,
  monitoring: Monitoring,
  'blocked-requests': BlockedRequests,
  'message-logs': MessageLogs,
  'payment-logs': PaymentLogs,
  'campaign-logs': CampaignLogs,
  'campaign-recipient-logs': CampaignRecipients,
  'alert-rules': Alerts,
  'api-keys': Keys,
  settings: Settings,
  'own-errors': OwnErrors,
};
