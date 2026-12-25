import type { CustomSections } from '@dashapp/platform-ui';
import { AcceptanceLog } from './AcceptanceLog.tsx';
import { Appeals } from './Appeals.tsx';
import { Contracts } from './Contracts.tsx';
import { ContentChecks } from './ContentChecks.tsx';
import { Documents } from './Documents.tsx';
import { GrievanceOfficer } from './GrievanceOfficer.tsx';
import { Grievances } from './Grievances.tsx';
import { PaperGroups } from './PaperGroups.tsx';
import { Consents, Policies } from './Policies.tsx';
import { Reports } from './Reports.tsx';
import { Requests } from './Requests.tsx';
import { RiskOverview } from './RiskOverview.tsx';
import { Settings } from './Settings.tsx';
import { SignatureRequests } from './SignatureRequests.tsx';
import { Templates } from './Templates.tsx';
import { Types } from './Types.tsx';

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = {
  documents: Documents,
  contracts: Contracts,
  templates: Templates,
  'paper-groups': PaperGroups,
  signatures: SignatureRequests,
  requests: Requests,
  policies: Policies,
  consents: Consents,
  'acceptance-log': AcceptanceLog,
  grievances: Grievances,
  'grievance-officer': GrievanceOfficer,
  appeals: Appeals,
  types: Types,
  reports: Reports,
  'content-checks': ContentChecks,
  'risk-overview': RiskOverview,
  settings: Settings,
};
