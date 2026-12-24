import type { CustomSections } from '@dashapp/platform-ui';
import { Assistant } from './Assistant.tsx';
import { AssistantAccess } from './AssistantAccess.tsx';
import { AssistantFeedback } from './AssistantFeedback.tsx';
import { AssistantHandovers } from './AssistantHandovers.tsx';
import { AssistantKnowledge } from './AssistantKnowledge.tsx';
import { AssistantLog } from './AssistantLog.tsx';
import { AssistantReport } from './AssistantReport.tsx';
import { AssistantSetup } from './AssistantSetup.tsx';
import { Calls } from './calls.tsx';
import { Checks } from './Checks.tsx';
import { Dashboard } from './Dashboard.tsx';
import { FeaturesDashboard } from './FeaturesDashboard.tsx';
import { Flows } from './Flows.tsx';
import { Help } from './Help.tsx';
import { History } from './History.tsx';
import { LibraryDashboard } from './LibraryDashboard.tsx';
import { Limits } from './Limits.tsx';
import { LimitSettings } from './LimitSettings.tsx';
import { Models } from './Models.tsx';
import { MonitoringSettings } from './MonitoringSettings.tsx';
import { Notetaker } from './Notetaker.tsx';
import { NotetakerSettings } from './NotetakerSettings.tsx';
import { Prompts } from './Prompts.tsx';
import { Requests } from './Requests.tsx';

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = {
  dashboard: Dashboard,
  assistant: Assistant,
  help: Help,
  checks: Checks,
  'assistant-access': AssistantAccess,
  'assistant-feedback': AssistantFeedback,
  'assistant-handovers': AssistantHandovers,
  'assistant-knowledge': AssistantKnowledge,
  'assistant-log': AssistantLog,
  'assistant-report': AssistantReport,
  'assistant-setup': AssistantSetup,
  'features-dashboard': FeaturesDashboard,
  'library-dashboard': LibraryDashboard,
  prompts: Prompts,
  flows: Flows,
  limits: Limits,
  history: History,
  requests: Requests,
  'limit-settings': LimitSettings,
  models: Models,
  usage: Calls,
  'monitoring-settings': MonitoringSettings,
  notetaker: Notetaker,
  'notetaker-settings': NotetakerSettings,
};
