import type { CustomSections } from '@dashapp/platform-ui';
import { Alerts } from './Alerts.tsx';
import { AppDownloads } from './AppDownloads.tsx';
import { Costs, Growth, Revenue, Testing, WorkingTime } from './Dashboards.tsx';
import { DataAccess } from './DataAccess.tsx';
import { AppErrors, AutomatedTests, Campaigns, Content, Customers, Forms, Legal, Links, ManualTests, Messages, Money, Payments, Payouts, People, Safety, SocialAccounts, Staff, StoredFiles, Support } from './Departments.tsx';
import { Events } from './Events.tsx';
import { Funnels } from './Funnels.tsx';
import { Journeys } from './Journeys.tsx';
import { GoogleTags } from './GoogleTags.tsx';
import { Heatmaps } from './Heatmaps.tsx';
import { Insights } from './Insights.tsx';
import { Jobs } from './Jobs.tsx';
import { Live } from './Live.tsx';
import { Mails } from './Mails.tsx';
import { MyDashboards } from './MyDashboards.tsx';
import { DashAppUse } from './OwnUse.tsx';
import { Planner } from './Planner.tsx';
import { Predictions } from './Predictions.tsx';
import { ProductOverview } from './ProductOverview.tsx';
import { CodeQuality, GoogleInsights, StoreInsights } from './Providers.tsx';
import { Recordings } from './Recordings.tsx';
import { Replays } from './Replays.tsx';
import { Reports } from './Reports.tsx';
import { Retention } from './Retention.tsx';
import { Clickstream, Screens } from './Screens.tsx';
import { ComponentHeatmap } from './ComponentHeatmap.tsx';
import { Sessions } from './Sessions.tsx';
import { StoredData } from './StoredData.tsx';
import { TeamTargets } from './TeamTargets.tsx';
import { AnswerTimes, BackgroundJobs, DatabaseUse, ServerKeys, ServerUse, StressTests } from './Technical.tsx';
import { TimeSpent } from './TimeSpent.tsx';
import { Tracking } from './Tracking.tsx';
import { TrackingHealth } from './TrackingHealth.tsx';
import { TrackingRules } from './TrackingRules.tsx';
import { Users } from './Users.tsx';
import { Visitors } from './Visitors.tsx';

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = {
  dashboards: MyDashboards,
  insights: Insights,
  product: ProductOverview,
  visitors: Visitors,
  live: Live,
  events: Events,
  sessions: Sessions,
  screens: Screens,
  journeys: Journeys,
  clickstream: Clickstream,
  heatmaps: Heatmaps,
  'component-heatmaps': ComponentHeatmap,
  funnels: Funnels,
  retention: Retention,
  'time-spent': TimeSpent,
  users: Users,
  predictions: Predictions,
  tracking: Tracking,
  'google-tags': GoogleTags,
  'tracking-health': TrackingHealth,
  'tracking-rules': TrackingRules,
  'data-access': DataAccess,
  'stored-data': StoredData,
  recordings: Recordings,
  'team-targets': TeamTargets,
  planner: Planner,
  growth: Growth,
  installs: AppDownloads,
  revenue: Revenue,
  costs: Costs,
  'working-time': WorkingTime,
  payments: Payments,
  payouts: Payouts,
  support: Support,
  people: People,
  staff: Staff,
  legal: Legal,
  forms: Forms,
  links: Links,
  money: Money,
  customers: Customers,
  messages: Messages,
  campaigns: Campaigns,
  content: Content,
  testing: Testing,
  'manual-tests': ManualTests,
  'automated-tests': AutomatedTests,
  'stress-tests': StressTests,
  'app-errors': AppErrors,
  social: SocialAccounts,
  safety: Safety,
  'stored-files': StoredFiles,
  'code-quality': CodeQuality,
  'google-analytics': GoogleInsights,
  'store-insights': StoreInsights,
  'dashapp-use': DashAppUse,
  replays: Replays,
  'server-use': ServerUse,
  'database-use': DatabaseUse,
  'answer-times': AnswerTimes,
  'background-jobs': BackgroundJobs,
  'server-keys': ServerKeys,
  alerts: Alerts,
  mails: Mails,
  reports: Reports,
  jobs: Jobs,
};
