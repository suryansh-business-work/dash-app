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
  loyaltyOn: boolean; spendPerPoint: number; earnIn: string[]; expireDays: number; remindDays: number; welcomePoints: number; birthdayPoints: number;
  referralsOn: boolean; referralPoints: number; friendPoints: number; notifyCustomers: boolean; savedAt: string; savedBy: string;
};

/** `reviews/figures`: `stars` holds how many gave 1 to 5; `feelings` leaves out what nobody felt. */
export type ReviewFigures = {
  reviews: number; average: number | null; answered: number; stars: number[]; feelings: Partial<Record<Feeling, number>>;
  themes: ({ theme: string; reviews: number } & Record<Feeling, number>)[];
  months: { month: string; reviews: number; average: number | null }[];
  places: { id: string; name: string; reviews: number; average: number | null; toAnswer: number; complaints: number }[];
};
export type Feeling = 'positive' | 'mixed' | 'negative';
export type ReviewRules = { lowStars: number; dueDays: number; owner: string; tone: string; savedAt: string; savedBy: string };
/** Rows of a file that could not be taken are named in `problems`. */
export type Imported = { added: number; known: number; problems: { row: number; why: string }[] };
/** `google` is where guests write a review, '' while the place has no page there. */
export type ReviewLink = {
  id: string; name: string; code: string; active: boolean; place: string | null; google: string; counts: { scans: number; stars: number; google: number; private: number };
};
/** A place as the connected Google account names it. */
export type GooglePlace = { location: string; name: string; address: string };
/** What the page behind a review link shows. */
export type ReviewAsk = { business: string; place: string; city: string; google: string };
