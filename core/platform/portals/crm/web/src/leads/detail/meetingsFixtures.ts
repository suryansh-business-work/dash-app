/** Sample answers of the meetings and known-people routes for the tests. */
import { member } from '../../fixtures.ts';
import type { KnownPeople, KnownPerson, LeadMeetings, MeetingCounts, MeetingItem, MeetingNotes } from './meetingsApi.ts';

/** The signed-in member of an organization that also uses the AI portal. */
export const withAi = { ...member, orgs: [{ ...member.orgs[0]!, portals: ['crm', 'ai'] }] };

export const NOTES: MeetingNotes = {
  summary: 'We will start with lunches.',
  decisions: ['Start with 40 lunches'],
  actionItems: [{ text: 'Send the menu', owner: 'Sam', due: '2026-12-31' }, { text: 'Call the supplier', owner: '', due: 'Monday' }, { text: 'Order flowers', owner: '', due: '' }],
  followUps: ['Meet again in January'],
  blockers: ['No kitchen yet'],
};

export const NOT_KEPT = { note: false, noteId: null, noteBy: null, tasks: [], everKept: false };

export const meeting = (over: Partial<MeetingItem> = {}): MeetingItem => ({
  kind: 'meeting', id: 'm1', meeting: 'm1', title: 'Kickoff', status: 'completed', bucket: 'completed', scheduledAt: '2026-12-30T10:00:00Z', use: 'sales',
  askedBy: 'sam@acme.com', lead: { id: 'l1', name: 'Blue Cafe' }, notesStatus: 'ready', reviewed: true, reviewedBy: 'sam@acme.com', error: '', hasNotes: true,
  kept: NOT_KEPT, url: 'https://ai.acme.test/o/acme/notetaker?meeting=m1', updatedAt: '2026-12-30T11:00:00Z', notes: NOTES, ...over,
});

export const asked = (over: Partial<MeetingItem> = {}): MeetingItem => meeting({
  kind: 'request', id: 'r1', meeting: '', title: 'Call with Blue Cafe', status: 'waiting', bucket: 'upcoming', scheduledAt: '', reviewed: false, reviewedBy: '',
  hasNotes: false, kept: null, url: '', notes: undefined, ...over,
});

export const counts = (over: Partial<MeetingCounts> = {}): MeetingCounts => ({ total: 1, upcoming: 0, live: 0, completed: 1, failed: 0, toReview: 0, ...over });
export const meetings = (items: MeetingItem[], over: Partial<MeetingCounts> = {}): LeadMeetings => ({ items, counts: counts({ total: items.length, ...over }) });

export const person = (over: Partial<KnownPerson> = {}): KnownPerson => ({
  key: 'ecomm.customers:c1', kind: 'customer', label: 'Customer', portal: 'ecomm', module: 'customers', name: 'Asha Rao', email: 'asha@blue.in', phone: '+91 98765 43210',
  via: 'email', byHand: false, lastSeen: '', devices: [], ...over,
});
export const known = (items: KnownPerson[] = [], rejected: KnownPerson[] = []): KnownPeople => ({ items, rejected });
