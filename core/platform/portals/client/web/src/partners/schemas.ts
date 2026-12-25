/** The rules of the pages for people outside the organization: the limits and messages the server checks. */
import { formatMoney, msg, rules, t, y } from '@dashapp/platform-ui';
import type { Agreement, OwnWallet, Question, SentFile } from './api.ts';

const text = (max: number) => y.string().trim().default('').max(max, `At most ${max} characters`);
const files = () => y.array(y.mixed<SentFile>().defined()).default([]);
/** An empty field passes: whether one is needed is said apart. */
const filled = (passes: (v: string) => boolean) => (v: string | undefined) => !v || passes(v);

const ADDRESS = msg('Enter an email address like name@example.com');
export const emailSchema = y.object({
  email: text(254).required(ADDRESS).test('email', ADDRESS, filled((v) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(v))),
  website: y.string().default(''),
});
export const codeSchema = y.object({
  code: y.string().transform((typed: string) => typed.replace(/\D/g, '')).default('').matches(/^\d{6}$/, msg('Type the 6 digits from the email.')),
});

const CHECKS: Record<string, [(v: string) => boolean, string]> = {
  number: [(v) => Number.isFinite(Number(v)), msg('Enter a number.')],
  url: [(v) => /^https?:\/\//.test(v), msg('Enter an address that starts with https://.')],
};

function answer(q: Question) {
  let one = text(q.type === 'longtext' ? 4000 : 300);
  const check = CHECKS[q.type];
  if (check) one = one.test('kind', check[1], filled(check[0]));
  return q.required ? one.required(msg('Answer this question.')) : one;
}

/** The application form of one organization: its own questions, and a kind when it offers any. */
export const applicationSchema = (questions: Question[], kinds: boolean, agreements: Agreement[] = []) => y.object({
  kind: kinds ? y.string().required(msg('Choose what you apply for.')) : y.string().default(''),
  name: text(120).required(msg('Enter your name.')),
  company: text(160),
  phone: text(30),
  answers: y.object(Object.fromEntries(questions.map((q) => [q.key, answer(q)]))),
  files: files(),
  agreement: agreements.length === 0 ? y.mixed<{ name: string; hashes: string[] }>() : y.object({
    name: text(120).required(msg('Type your full name to sign.')),
    hashes: y.array(y.string().defined()).default([]).test('read', msg('Read it to the end first.'), (read) => agreements.every((a) => read.includes(a.hash))),
  }),
  consent: y.boolean().oneOf([true], msg('Tick this to go on.')).required(),
});

export const replySchema = y.object({ text: text(4000).required(msg('Write a message.')), files: files() });
export const supportSchema = y.object({ title: text(160).required(msg('Say what it is about.')), text: text(4000).required(msg('Write a message.')), files: files() });
export const serviceSchema = y.object({ about: y.string().required(msg('Choose one from the list.')), text: text(4000), files: files() });
export const paperSchema = y.object({ text: text(4000), files: files().min(1, msg('Add the document.')) });
/** A withdrawal from one wallet: between its smallest amount and what is in it, to a checked account. */
export const withdrawSchema = ({ available, minimum, currency, accounts }: OwnWallet) => y.object({
  amount: rules.money().typeError(msg('Enter an amount.')).required(msg('Enter an amount.'))
    .min(minimum || 0.01, () => t('The minimum withdrawal is {{amount}}.', { amount: formatMoney(minimum || 0.01, currency) }))
    .max(available, () => t('You can withdraw up to {{amount}}.', { amount: formatMoney(available, currency) })),
  accountId: y.string().oneOf(accounts.filter((a) => a.verified).map((a) => a.id), msg('Choose one of your accounts.')).required(),
  note: text(500),
});

const NO_CONTACT = msg('Leave phone numbers, emails and links out. Whoever is interested tells us, and you can ask for their contact.');
/** A text everyone may read. */
const shared = (max: number) => text(max).test('contact', NO_CONTACT, filled((v) => !/\S@\S+\.[a-z]{2}|(\d[ ().-]*){10}|https?:\/\/|www\./i.test(v)));

/** A gig as the Website portal takes it; `rolesOf` gives the roles of a kind of work, so that one without any asks for none. */
export const gigSchema = (rolesOf: (kind: string) => string[]) => y.object({
  title: shared(120).required(msg('Say what the work is')).min(3, msg('Say what the work is')),
  category: y.string().default('').required(msg('Choose the kind of work')),
  roles: y.array(y.string().defined()).default([]).max(10, msg('Pick at most 10 roles'))
    .test('some', msg('Pick at least one role'), (picked, { parent }) => picked.length > 0 || rolesOf(parent.category).length === 0),
  description: shared(2000),
  workStart: rules.day().test('both', msg('Enter the first day too'), (from, { parent }) => Boolean(from) || !parent.workEnd),
  workEnd: rules.day().test('order', msg('This day is before the first one.'), (to, { parent }) => !to || to >= parent.workStart),
  city: shared(80).required(msg('Enter the city.')),
  area: shared(120),
  place: shared(160),
  budget: rules.money().max(1_000_000_000).nullable().default(null),
  budgetPer: y.string().default('gig').oneOf(['gig', 'day', 'hour']),
  openings: rules.whole(1, 1000),
});
const WHY = msg('Say why you need it, in a few words.');
export const reasonSchema = y.object({ reason: text(500).required(WHY).min(3, WHY) });

export const bannerSchema = y.object({
  tagline: text(120),
  colour: y.string().default('').matches(/^#[0-9a-f]{6}$/i, msg('Choose a colour, like #d10f49.')),
  logo: y.mixed<{ file?: string }>().required(),
  photo: y.mixed<{ file?: string }>().required(),
});

export const periodSchema = y.object({
  from: y.string().required(msg('Choose the first day.')),
  to: y.string().required(msg('Choose the last day.')).test('order', msg('This day is before the first one.'), (to, { parent }) => !to || to >= parent.from),
});
