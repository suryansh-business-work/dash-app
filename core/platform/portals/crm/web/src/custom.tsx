import type { CustomSections } from '@dashapp/platform-ui';
import { CustomFields } from './CustomFields.tsx';
import { CallPrompts } from './data/CallPrompts.tsx';
import { CallWorkflows } from './data/CallWorkflows.tsx';
import { OptionLists } from './data/OptionLists.tsx';
import { ServicesOffered } from './data/ServicesOffered.tsx';
import { EmailVerifier } from './EmailVerifier.tsx';
import { LeadStages } from './LeadStages.tsx';
import { AudiencePage } from './leads/audience/AudiencePage.tsx';
import { BulkSendsPage } from './leads/audience/BulkSends.tsx';
import { ImportPage } from './leads/import/ImportPage.tsx';
import { LeadsPage } from './leads/LeadsPage.tsx';
import { LocationsPage } from './leads/LocationsPage.tsx';
import { NoteTakerPage } from './leads/notetaker/NoteTakerPage.tsx';
import { HomeDashboard } from './leads/reports/HomeDashboard.tsx';
import { LeadsDashboardPage } from './leads/reports/LeadsDashboardPage.tsx';
import { LeadsFunnelPage } from './leads/reports/LeadsFunnelPage.tsx';
import { SurveyResults } from './leads/surveys/SurveyResults.tsx';
import { SurveySettings } from './leads/surveys/SurveySettings.tsx';
import { MailPage } from './mail/MailPage.tsx';
import { MoveLeads } from './MoveLeads.tsx';
import { Pipeline } from './Pipeline.tsx';
import { QualityAnalytics } from './QualityAnalytics.tsx';
import { QualitySettings } from './QualitySettings.tsx';
import { Reminders } from './Reminders.tsx';
import { Research } from './Research.tsx';
import { AiAnswering } from './data/AiAnswering.tsx';
import { EmailTemplateSettings } from './templates/settings/EmailTemplateSettings.tsx';
import { TemplatesPage } from './templates/TemplatesPage.tsx';
import { ForecastPage } from './sales/ForecastPage.tsx';
import { salesPage } from './sales/SalesPage.tsx';
import { ProfilePage, withCrmShell } from './shared/CrmShell.tsx';
import { DueBell } from './shared/DueBell.tsx';

/** Pages for the `custom` sections in portal.json, before the CRM shell goes round them. */
const pages: CustomSections = {
  home: HomeDashboard,
  leads: LeadsPage,
  audience: AudiencePage,
  pipeline: Pipeline,
  'leads-dashboard': LeadsDashboardPage,
  funnel: LeadsFunnelPage,
  notetaker: NoteTakerPage,
  quality: QualityAnalytics,
  research: Research,
  mail: MailPage,
  reminders: Reminders,
  broadcasts: BulkSendsPage,
  'email-verifier': EmailVerifier,
  'move-leads': MoveLeads,
  import: ImportPage,
  'lead-stages': LeadStages,
  'custom-fields': CustomFields,
  'quality-settings': QualitySettings,
  'lead-surveys': SurveySettings,
  'survey-results': SurveyResults,
  'email-templates': TemplatesPage,
  'email-settings': EmailTemplateSettings,
  'call-scripts': CallPrompts,
  'call-workflows': CallWorkflows,
  'ai-answering': AiAnswering,
  companies: salesPage('companies'),
  contacts: salesPage('contacts'),
  deals: salesPage('deals'),
  'deal-forecast': ForecastPage,
  'services-offered': ServicesOffered,
  'option-lists': OptionLists,
  'lead-locations': LocationsPage,
  profile: ProfilePage,
};

/** The bell in the header, and every page inside the CRM shell: the picked colour theme, the call window for the whole portal and "Page not found". */
export const custom: CustomSections = { header: DueBell, ...Object.fromEntries(Object.entries(pages).map(([id, Page]) => [id, withCrmShell(id, Page)])) };
