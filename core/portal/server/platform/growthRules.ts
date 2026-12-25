/** What the growth figures are, without the database, so the page can use it too. */
export const ORG_STATES = ['open', 'trial', 'pastDue', 'ended', 'suspended'] as const;
export type OrgState = (typeof ORG_STATES)[number];
export type Growth = {
  organizations: number;
  /** Made in the last 30 days. */
  fresh: number;
  /** Different people in organizations, and everybody who has an account here. */
  people: number; accounts: number;
  states: Record<OrgState, number>;
  /** By country, the most first; `''` is for those that did not say. */
  countries: Array<{ country: string; count: number }>;
  /** The last 12 months (UTC) as `YYYY-MM`, the oldest first. Deleted organizations are not counted. */
  months: Array<{ month: string; count: number }>;
  largest: Array<{ slug: string; name: string; people: number }>;
};
