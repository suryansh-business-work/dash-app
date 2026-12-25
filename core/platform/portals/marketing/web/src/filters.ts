/** The audience filters: which contact fields can be filtered, how, and why a filter is not finished yet (as the server says). */
import type { Group, Rule } from './api.ts';

export type FieldKind = 'text' | 'choice' | 'list' | 'number' | 'date' | 'activity' | 'followUp' | 'flag';

type Field = { key: string; label: string; kind: FieldKind; options?: Array<[string, string]> };
export const FIELDS: Field[] = [
  { key: 'name', label: 'Name', kind: 'text' },
  { key: 'email', label: 'Email', kind: 'text' },
  { key: 'phone', label: 'Phone', kind: 'text' },
  { key: 'company', label: 'Company', kind: 'text' },
  { key: 'city', label: 'City', kind: 'text' },
  { key: 'handle', label: 'Social handle', kind: 'text' },
  { key: 'origin', label: 'Came from', kind: 'choice' }, // its options are the organization's contact origins
  { key: 'stage', label: 'Stage', kind: 'choice', options: [['new', 'New'], ['contacted', 'Contacted'], ['replied', 'Replied'], ['qualified', 'Qualified'], ['converted', 'Converted'], ['lost', 'Lost']] },
  { key: 'tags', label: 'Tags', kind: 'list' },
  { key: 'optedOut', label: 'Opted out of', kind: 'list', options: [['marketing', 'Marketing'], ['service', 'Service updates'], ['notification', 'Notifications'], ['support', 'Support']] },
  { key: 'score', label: 'Score', kind: 'number' },
  { key: 'createdAt', label: 'Added', kind: 'date' },
  { key: 'lastActivity', label: 'Last activity', kind: 'activity' },
  { key: 'followUp', label: 'Follow-up', kind: 'followUp' },
  { key: 'whatsappOptedOut', label: 'Opted out of WhatsApp', kind: 'flag' },
  { key: 'hasEmail', label: 'Has an email', kind: 'flag' },
  { key: 'hasPhone', label: 'Has a phone', kind: 'flag' },
  { key: 'customer', label: 'Is a customer', kind: 'flag' },
  { key: 'customerSeen', label: 'Bought, booked or came by', kind: 'activity' },
  { key: 'visits', label: 'Visits', kind: 'number' },
  { key: 'spent', label: 'Money spent', kind: 'number' },
  { key: 'campaignSent', label: 'Got a campaign', kind: 'activity' },
  { key: 'campaignOpened', label: 'Opened a campaign', kind: 'activity' },
  { key: 'campaignClicked', label: 'Clicked in a campaign', kind: 'activity' },
  { key: 'campaignReplied', label: 'Answered a campaign', kind: 'activity' },
];
/** What the key of one of the organization's own contact fields starts with. */
export const OWN = 'own:';

export const OPS: Record<FieldKind, Array<[string, string]>> = {
  text: [['contains', 'contains'], ['not_contains', 'does not contain'], ['set', 'is filled in'], ['not_set', 'is empty']],
  choice: [['in', 'is one of'], ['not_in', 'is none of']],
  list: [['in', 'has any of'], ['not_in', 'has none of']],
  number: [['between', 'is between'], ['gte', 'is at least'], ['lte', 'is at most'], ['set', 'is filled in'], ['not_set', 'is empty']],
  date: [['between', 'is between'], ['last_days', 'in the last … days'], ['not_last_days', 'not in the last … days'], ['set', 'is filled in'], ['not_set', 'is empty']],
  activity: [['last_days', 'in the last … days'], ['not_last_days', 'not in the last … days'], ['ever', 'ever'], ['never', 'never']],
  followUp: [['overdue', 'is overdue'], ['today', 'is today'], ['next_days', 'in the next … days'], ['between', 'is between'], ['set', 'is set'], ['not_set', 'is not set']],
  flag: [['is_true', 'yes'], ['is_false', 'no']],
};

export const LIMITS = { groups: 10, rules: 20 };

export const fieldOf = (key: string): Field | undefined => (key.startsWith(OWN) && key !== OWN ? { key, label: key.slice(OWN.length), kind: 'text' } : FIELDS.find((f) => f.key === key));

/** What a filter needs next: "value", "values", "pair", "days" or nothing. */
export function input(rule: Rule): 'value' | 'values' | 'pair' | 'days' | 'number' | null {
  switch (rule.op) {
    case 'contains': case 'not_contains': return 'value';
    case 'in': case 'not_in': return 'values';
    case 'between': return 'pair';
    case 'last_days': case 'not_last_days': case 'next_days': return 'days';
    case 'gte': case 'lte': return 'number';
    default: return null;
  }
}

const isNumber = (s: string) => s.trim() !== '' && Number.isFinite(Number(s));
const isDay = (s: string) => /^\d{4}-\d{2}-\d{2}$/.test(s.trim());

export function ruleProblem(rule: Rule): string | null {
  const field = fieldOf(rule.field);
  if (!field) return 'Pick a filter';
  if (!OPS[field.kind].some(([op]) => op === rule.op)) return 'Pick how to compare it';
  const v = (rule.value ?? '').trim();
  const pair = (i: number) => (rule.values?.[i] ?? '').trim();
  switch (rule.op) {
    case 'in': case 'not_in': return (rule.values ?? []).length === 0 ? 'Pick at least one value' : null;
    case 'contains': case 'not_contains': return v ? null : 'Type what to look for';
    case 'gte': case 'lte': return isNumber(v) ? null : 'Enter a number';
    case 'between':
      if (field.kind === 'number') return isNumber(pair(0)) && isNumber(pair(1)) && Number(pair(0)) <= Number(pair(1)) ? null : 'Enter both numbers, smallest first';
      return isDay(pair(0)) && isDay(pair(1)) && pair(0) <= pair(1) ? null : 'Pick both dates, earliest first';
    case 'last_days': case 'not_last_days': case 'next_days': {
      const n = Number(v);
      return Number.isInteger(n) && n >= 1 && n <= 3650 && v !== '' ? null : 'Enter a whole number of days from 1 to 3650';
    }
    default: return null;
  }
}

/** The first unfinished filter, as "Group 1, filter 2: …", or null. */
export function groupsProblem(groups: Group[]): string | null {
  for (const [g, group] of groups.entries()) {
    for (const [r, rule] of group.rules.entries()) {
      const p = ruleProblem(rule);
      if (p) return `Group ${g + 1}, filter ${r + 1}: ${p}`;
    }
  }
  return null;
}

export const filterCount = (groups: Group[]) => groups.reduce((n, g) => n + g.rules.length, 0);

export function parseGroups(raw: unknown): Group[] {
  if (typeof raw !== 'string' || !raw.trim()) return [];
  try {
    const v: unknown = JSON.parse(raw);
    return Array.isArray(v) ? (v as Group[]) : [];
  } catch {
    return [];
  }
}
