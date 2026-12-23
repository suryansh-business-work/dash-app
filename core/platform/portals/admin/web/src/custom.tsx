import type { CustomSections } from '@dashapp/platform-ui';
import { AccessChanges, MemberHistory } from './AccessChanges.tsx';
import { AppSettings } from './AppSettings.tsx';
import { Approvals } from './Approvals.tsx';
import { BadgeAwards } from './BadgeAwards.tsx';
import { Badges } from './Badges.tsx';
import { Branding } from './Branding.tsx';
import { Categories } from './Categories.tsx';
import { TeamCalls } from './chat/TeamCalls.tsx';
import { TeamChat } from './chat/TeamChat.tsx';
import { EmailValidations } from './EmailValidations.tsx';
import { Departments, Locations, Partners, Policies, Subscribers } from './Lists.tsx';
import { Identity } from './identity/Identity.tsx';
import { LiveBoard } from './LiveBoard.tsx';
import { Members } from './Members.tsx';
import { Benefits, Plans } from './Membership.tsx';
import { PartnerOnboarding } from './onboarding/PartnerOnboarding.tsx';
import { RoleHistory } from './RoleHistory.tsx';
import { Roles } from './Roles.tsx';
import { ServiceAreas } from './ServiceAreas.tsx';
import { UploadSettings } from './UploadSettings.tsx';
import { UsersDashboard } from './UsersDashboard.tsx';
import { Waitlist } from './waitlist/Waitlist.tsx';

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = {
  members: Members,
  'access-changes': AccessChanges,
  'member-history': MemberHistory,
  'users-dashboard': UsersDashboard,
  live: LiveBoard,
  'team-chat': TeamChat,
  'team-calls': TeamCalls,
  roles: Roles,
  'role-history': RoleHistory,
  approvals: Approvals,
  identity: Identity,
  departments: Departments,
  locations: Locations,
  'service-areas': ServiceAreas,
  waitlist: Waitlist,
  categories: Categories,
  policies: Policies,
  partners: Partners,
  'partner-onboarding': PartnerOnboarding,
  plans: Plans,
  benefits: Benefits,
  subscribers: Subscribers,
  badges: Badges,
  'badge-awards': BadgeAwards,
  'email-validations': EmailValidations,
  branding: Branding,
  'app-settings': AppSettings,
  'upload-settings': UploadSettings,
};
