import type { CustomSections } from '@dashapp/platform-ui';
import { Activity } from './Activity.tsx';
import { Alerts, AlertsBell } from './Alerts.tsx';
import { Analytics } from './Analytics.tsx';
import { Approvals } from './Approvals.tsx';
import { Audiences } from './Audiences.tsx';
import { Banners } from './Banners.tsx';
import { Calendar } from './Calendar.tsx';
import { Campaigns } from './campaigns/Campaigns.tsx';
import { Competitors } from './competitors/Competitors.tsx';
import { Contests } from './contests/Contests.tsx';
import { Coupons } from './Coupons.tsx';
import { CustomerInbox } from './CustomerInbox.tsx';
import { Agents } from './Agents.tsx';
import { Enrollments } from './Enrollments.tsx';
import { Found } from './Found.tsx';
import { Inbox } from './Inbox.tsx';
import { Links } from './Links.tsx';
import { DoNotContact } from './DoNotContact.tsx';
import { Drive } from './media/Drive.tsx';
import { Media } from './media/Media.tsx';
import { Reels } from './reels/Reels.tsx';
import { Notifications } from './Notifications.tsx';
import { Posts } from './planner/Posts.tsx';
import { Points } from './points/Points.tsx';
import { Preferences } from './Preferences.tsx';
import { PushDevices } from './PushDevices.tsx';
import { Sequences } from './Sequences.tsx';
import { Automation } from './social/Automation.tsx';
import { Chats } from './social/Chats.tsx';
import { Followers } from './social/Followers.tsx';
import { Mentions } from './social/Mentions.tsx';
import { Tasks } from './Tasks.tsx';
import { Website } from './website/Website.tsx';
import { Winback } from './Winback.tsx';

/** Pages for the `custom` sections in portal.json, and the bell in the header. */
export const custom: CustomSections = {
  header: AlertsBell,
  alerts: Alerts,
  campaigns: Campaigns,
  calendar: Calendar,
  approvals: Approvals,
  tasks: Tasks,
  audiences: Audiences,
  'do-not-contact': DoNotContact,
  preferences: Preferences,
  sequences: Sequences,
  agents: Agents,
  found: Found,
  winback: Winback,
  enrollments: Enrollments,
  links: Links,
  coupons: Coupons,
  posts: Posts,
  inbox: Inbox,
  chats: Chats,
  followers: Followers,
  mentions: Mentions,
  'social-automation': Automation,
  notifications: Notifications,
  'customer-notifications': CustomerInbox,
  'push-devices': PushDevices,
  banners: Banners,
  media: Media,
  drive: Drive,
  reels: Reels,
  website: Website,
  contests: Contests,
  points: Points,
  competitors: Competitors,
  analytics: Analytics,
  activity: Activity,
};
