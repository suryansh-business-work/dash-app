/** Gigs on the wire, and the rules of their forms: the same as the server's (`server/src/gigs/`), which checks again. */
import { formatMoney, rules, y } from '@dashapp/platform-ui';
import { num, txt, type Rec } from '../api.ts';
import { day, many, strings } from '../common.tsx';

/** A kind of work and its roles; `active` off: nothing new takes it. */
export type Category = { id: string; name: string; description: string; roles: string[]; active: boolean };
export type Offered = Omit<Category, 'active'>;
export type GigSetup = {
  version: number; open: boolean; partnerPosts: string; revealBy: string; alertEmail: string; intro: string; consent: string; standardConsent: string;
  categories: Category[];
};
export type SetupAnswer = { setup: GigSetup; canEdit: boolean; boardUrl: string };
export type GigRow = { gig: Rec; categoryName: string; over: boolean; interests: number };
export type GigNumbers = Record<'total' | 'open' | 'closed' | 'review' | 'interests' | 'freelancers' | 'posters' | 'categories', number>;
export type GigList = { rows: GigRow[]; numbers: GigNumbers; canReveal: boolean; setup: GigSetup; boardUrl: string };
/** A freelancer as a list shows them: never how to reach them. */
export type Freelancer = {
  freelancer: string; name: string; categories: string[]; skills: string[]; city: string; area: string; bio: string; portfolioUrl: string;
  experienceYears: number; available: boolean; blocked: boolean; joinedAt: string;
};
export type Interest = Freelancer & { id: string; message: string; at: string };
export type Directory = {
  items: Array<Freelancer & { interests: number }>; total: number; page: number; pageSize: number; cities: string[]; categories: Category[];
  canReveal: boolean; canManage: boolean;
};
export type Contact = { name: string; email: string; phone: string };
export type ContactView = { id: string; by: string; kind: string; name: string; reason: string; gigTitle: string; at: string };

export const GIG_STATUS = { review: ['To review', 'info'], open: ['Open', 'good'], closed: ['Closed', 'neutral'], rejected: ['Not accepted', 'bad'] } as const;
export const BUDGET_PER = [['gig', 'The whole gig'], ['day', 'A day'], ['hour', 'An hour']] as const;
export const PARTNER_POSTS = [['off', 'No'], ['review', 'Yes, after someone looked at it'], ['publish', 'Yes, at once']] as const;
export const REVEAL_BY = [['managers', 'Owners and admins'], ['members', 'Everyone who works in this portal']] as const;

/** What a gig's record and its public page have alike. */
export type GigFacts = Record<string, unknown>;

/** "20 Dec 2026 to 22 Dec 2026"; '' without a date. */
export function workDays({ workStart, workEnd }: GigFacts): string {
  const [from, to] = [day(workStart as string | null), day(workEnd as string | null)];
  return to && to !== from ? `${from} to ${to}` : from;
}
const PER: Record<string, string> = { day: ' a day', hour: ' an hour' };
/** "₹5,000 a day"; '' when the gig names no budget. */
export const pay = (g: GigFacts, currency?: string) => (typeof g.budget === 'number' ? `${formatMoney(g.budget, currency)}${PER[g.budgetPer as string] ?? ''}` : '');
/** "Town hall, Baner, Pune". */
export const where = (g: GigFacts) => [g.place, g.area, g.city].filter(Boolean).join(', ');
export const needed = (g: GigFacts) => many(g.openings as number, 'person', 'people');

// ---- Rules ----

export const NO_CONTACT = 'Leave phone numbers, emails and links out. Contacts are shown only to people who may see them.';
const CONTACT = /[^\s@]+@[^\s@]+\.[a-z]{2,}|\+?\d(?:[ ().-]*\d){9,}|https?:\/\/|www\./i;
/** A text others read: no contact in it. */
const open = (max: number) => rules.text(max).test('contact', NO_CONTACT, (v) => !CONTACT.test(v));
const list = (max: number) => y.array().of(y.string().trim().required()).max(max).default([]);
const short = (what: string) => ['long', `Use 40 characters or fewer for a ${what}`, (v: string[]) => v.every((x) => x.length <= 40)] as const;

const emptyGig = {
  title: '', description: '', category: '', roles: [] as string[], workStart: '', workEnd: '', city: '', area: '', place: '', budget: '', budgetPer: 'gig', openings: '1',
};
export function gigForm(gig: Rec | null): typeof emptyGig {
  if (!gig) return emptyGig;
  const texts = Object.fromEntries((['title', 'description', 'category', 'workStart', 'workEnd', 'city', 'area', 'place', 'budgetPer'] as const).map((key) => [key, txt(gig, key)]));
  return { ...emptyGig, ...texts, roles: strings(gig.values.roles), budget: String(num(gig, 'budget') ?? ''), openings: String(num(gig, 'openings')) };
}

/** `rolesOf` answers the roles of a category, so that one without roles asks for none. */
export const gigSchema = (rolesOf: (category: string) => readonly string[]) => y.object({
  title: open(120).min(3, 'Say what the work is').required('Say what the work is'),
  description: open(2000),
  category: y.string().required('Choose a category'),
  roles: list(10).when('category', ([category], s) => (rolesOf(category as string).length ? s.min(1, 'Pick at least one role') : s)),
  workStart: rules.day().when('workEnd', ([end], s) => (end ? s.required('Enter the first day too') : s)),
  workEnd: rules.day().test('order', 'The last day is before the first', (v, { parent }) => !v || !parent.workStart || v >= parent.workStart),
  city: open(80).required('City is required'), area: open(120), place: open(160),
  budget: rules.money().max(1_000_000_000).nullable().default(null), budgetPer: y.string().required(),
  openings: rules.whole(1, 1000, 'Enter a whole number from 1 to 1000'),
});

export const REASON = y.object({ reason: rules.text(500).min(3, 'Say why you need it').required('Say why you need it') });
export const NOTE = y.object({ note: rules.text(1000).min(3, 'Tell the partner why').required('Tell the partner why') });

export const setupSchema = y.object({
  open: y.boolean(), partnerPosts: y.string().required(), revealBy: y.string().required(), alertEmail: rules.email(), intro: open(1000), consent: rules.text(1000),
  categories: y.array().max(60).of(y.object({
    id: y.string().default(''), name: rules.text(80).min(2, 'Name it').required('Name it'), description: rules.text(300), roles: list(30).test(...short('role')), active: y.boolean(),
  })).default([]).test('twice', 'Two categories have the same name', (v) => new Set(v.map((c) => c.name.toLowerCase())).size === v.length),
});

export type Profile = {
  name: string; phone: string; categories: string[]; skills: string[]; city: string; area: string; bio: string; portfolioUrl: string; experienceYears: number; available: boolean;
};
const emptyProfile: Profile = { name: '', phone: '', categories: [], skills: [], city: '', area: '', bio: '', portfolioUrl: '', experienceYears: 0, available: true };
export const profileForm = (p: Profile = emptyProfile) => ({ ...p, experienceYears: String(p.experienceYears) });
export const profileSchema = y.object({
  name: open(80).min(2, 'Name is required').required('Name is required'),
  phone: rules.phone().required('Enter a valid phone number'),
  categories: list(5).min(1, 'Pick at least one category'),
  skills: list(15).min(1, 'Add at least one skill').test(...short('skill')).test('contact', NO_CONTACT, (v) => !v.some((x) => CONTACT.test(x))),
  city: open(80).required('City is required'), area: open(120), bio: open(1000), portfolioUrl: rules.url(),
  experienceYears: rules.whole(0, 60, 'Enter a whole number from 0 to 60'), available: y.boolean(),
});
/** A new profile also takes the email, the consent and, when the forms ask one, the sum. */
export const joinSchema = (asks: boolean) => profileSchema.concat(y.object({
  email: rules.email().required('Enter a valid email'),
  consent: y.boolean().oneOf([true], 'Agree to this to join'),
  answer: asks ? rules.text(10).required('Answer the sum') : rules.text(10),
  website: rules.text(),
}));
export const EMAIL_ONLY = y.object({ email: rules.email().required('Enter a valid email') });
export const MESSAGE = y.object({ message: open(500) });
