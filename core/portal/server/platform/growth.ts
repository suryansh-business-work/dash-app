/** How the platform grows, for super-admins: organizations by state, country and month, the largest ones, and people. */
import { users } from '../auth.ts';
import { ORG_STATES, type Growth, type OrgState } from './growthRules.ts';
import { ended, type Subscription } from './planRules.ts';
import { members, orgs, type OrgDoc } from './tenants.ts';

const DAY_MS = 86_400_000;
const LARGEST = 10;

/** One state for each organization: the one that says most about whether its people can work. */
export function stateOf(status: OrgDoc['status'], plan: Subscription | null | undefined, now = Date.now()): OrgState {
  if (status === 'suspended') return 'suspended';
  if (!plan) return 'open';
  if (ended(plan, now)) return 'ended';
  return plan.status === 'trial' || plan.status === 'pastDue' ? plan.status : 'open';
}

/** The 12 months that end with this one. */
export function lastMonths(now: Date): string[] {
  return Array.from({ length: 12 }, (_, i) => new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() - 11 + i, 1)).toISOString().slice(0, 7));
}

const countOf = <T>(list: T[]): Map<T, number> => list.reduce((map, key) => map.set(key, (map.get(key) ?? 0) + 1), new Map<T, number>());

export async function growth(now = new Date()): Promise<Growth> {
  const [all, sizes, people, accounts] = await Promise.all([
    orgs().find({}, { projection: { name: 1, status: 1, createdAt: 1, 'profile.country': 1, subscription: 1 } }).toArray(),
    members().aggregate<{ _id: string; n: number }>([{ $group: { _id: '$org', n: { $sum: 1 } } }]).toArray(),
    members().aggregate<{ n: number }>([{ $group: { _id: '$email' } }, { $count: 'n' }]).toArray(),
    users().estimatedDocumentCount(),
  ]);
  const size = new Map(sizes.map(({ _id, n }) => [_id, n]));
  const states = countOf(all.map((org) => stateOf(org.status, org.subscription, now.getTime())));
  const months = countOf(all.map((org) => org.createdAt.toISOString().slice(0, 7)));
  return {
    organizations: all.length, fresh: all.filter((org) => now.getTime() - org.createdAt.getTime() < 30 * DAY_MS).length,
    people: people[0]?.n ?? 0, accounts,
    states: Object.fromEntries(ORG_STATES.map((state) => [state, states.get(state) ?? 0])) as Record<OrgState, number>,
    countries: [...countOf(all.map((org) => org.profile?.country ?? ''))].map(([country, count]) => ({ country, count })).sort((a, b) => b.count - a.count || a.country.localeCompare(b.country)),
    months: lastMonths(now).map((month) => ({ month, count: months.get(month) ?? 0 })),
    largest: all.map((org) => ({ slug: org._id, name: org.name, people: size.get(org._id) ?? 0 })).filter((org) => org.people > 0).sort((a, b) => b.people - a.people || a.name.localeCompare(b.name)).slice(0, LARGEST),
  };
}
