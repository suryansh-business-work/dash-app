import type { CustomSections } from '@dashapp/platform-ui';
import { ApiKeys } from './ApiKeys.tsx';
import { Apps } from './Apps.tsx';
import { Certificates, Domains, PortMapping, StagingHosts } from './Domains.tsx';
import { AccountDeletions } from './Deletions.tsx';
import { DnsRecords } from './Dns.tsx';
import { Errors } from './Errors.tsx';
import { FeatureFlags } from './FeatureFlags.tsx';
import { Incidents } from './Incidents.tsx';
import { Meetings } from './Meetings.tsx';
import { Monitors } from './Monitors.tsx';
import { NoteTaker } from './NoteTaker.tsx';
import { Environments, PackageUpdates, PortalHealth, RuntimeHealth } from './Operations.tsx';
import { BlockedClients, RateLimits, Systems } from './RateLimits.tsx';
import { VerificationRequests } from './Security.tsx';
import { Payments } from './Payments.tsx';
import { PortalModes } from './PortalModes.tsx';
import { Releases } from './Releases.tsx';
import { Reports } from './Reports.tsx';
import { Secrets } from './Secrets.tsx';
import { Database, Server } from './Server.tsx';
import { AppBuilds } from './AppBuilds.tsx';
import { Commands } from './Commands.tsx';
import { Containers } from './Containers.tsx';
import { DataClone } from './DataClone.tsx';
import { ServerActivity } from './ServerActivity.tsx';
import { ServerBackups } from './ServerBackups.tsx';
import { Settings } from './Settings.tsx';
import { SignIns } from './SignIns.tsx';
import { StatusPage } from './StatusPage.tsx';
import { StoreStatus } from './Stores.tsx';
import { ItDesk, ItPeople } from './ItDesk.tsx';
import { AccessRequests, Applications, ChangeRequests, Devices, Licences, PurchaseRequests } from './ItLists.tsx';
import { LiveTranscription } from './speech/Live.tsx';
import { Transcription } from './speech/Transcription.tsx';

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = {
  errors: Errors,
  releases: Releases,
  'runtime-health': RuntimeHealth,
  'portal-health': PortalHealth,
  'portal-modes': PortalModes,
  server: Server,
  database: Database,
  'status-page': StatusPage,
  monitors: Monitors,
  incidents: Incidents,
  meetings: Meetings,
  'status-reports': Reports,
  'feature-flags': FeatureFlags,
  'mobile-apps': Apps,
  'store-status': StoreStatus,
  'package-updates': PackageUpdates,
  environments: Environments,
  domains: Domains,
  'dns-records': DnsRecords,
  'staging-hosts': StagingHosts,
  'port-mapping': PortMapping,
  'ssl-certificates': Certificates,
  'rate-limits': RateLimits,
  'rate-limit-systems': Systems,
  'blocked-clients': BlockedClients,
  'sign-ins': SignIns,
  'login-verifications': VerificationRequests,
  'deletion-requests': AccountDeletions,
  backups: ServerBackups,
  docker: Containers,
  commands: Commands,
  'data-clone': DataClone,
  'installer-files': AppBuilds,
  'note-taker': NoteTaker,
  'server-activity': ServerActivity,
  secrets: Secrets,
  payments: Payments,
  'api-keys': ApiKeys,
  transcription: Transcription,
  'live-transcription': LiveTranscription,
  'it-desk': ItDesk,
  'it-people': ItPeople,
  'it-assets': Devices,
  'it-licences': Licences,
  'it-apps': Applications,
  'it-access': AccessRequests,
  'it-purchases': PurchaseRequests,
  'it-changes': ChangeRequests,
  settings: Settings,
};
