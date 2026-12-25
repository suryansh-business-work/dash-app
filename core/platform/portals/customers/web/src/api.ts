/** What the Customers portal's own API answers (`../../server/src`). Moments are ISO in UTC, days `YYYY-MM-DD`, amounts in the organization's currency. */
import type { PortalRecord } from '@dashapp/platform-ui';

/** Everything about one customer; each list newest first. */
export type CustomerPage = {
  customer: PortalRecord; activity: PortalRecord[]; points: PortalRecord[]; vouchers: PortalRecord[]; feedback: PortalRecord[]; signIns: PortalRecord[];
};
/** A segment counted now, with its first 200 customers. */
export type SegmentPage = { segment: PortalRecord; items: PortalRecord[]; total: number };
export type Sent = { sent: number; skipped: number };
export type Settings = {
  loyaltyOn: boolean; spendPerPoint: number; earnIn: string[]; expireDays: number; welcomePoints: number; birthdayPoints: number; notifyCustomers: boolean; savedAt: string; savedBy: string;
};
