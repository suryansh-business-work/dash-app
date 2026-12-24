/** The forms of the AI pages, checked the way the server checks them. */
import { rules, y } from '@dashapp/platform-ui';
import type { Channel } from './flowKinds.tsx';
import type { Scope } from './api.ts';

const MAX_USD = 100000;
const note = rules.text(300);
/** A text typed as a list. */
const list = (by: RegExp) => y.array(y.string().defined()).defined().transform((_, typed: string) => typed.split(by).map((s) => s.trim()).filter(Boolean));

const usd = (min: number) => y.number().typeError('Enter a number.').min(min, `Enter ${min} or more.`).max(MAX_USD, `Enter ${MAX_USD} or less.`);
const WHOLE = 'Enter a whole number of 1 or more.';
/** Empty is "no limit", null for the server. */
const tokens = y.number().nullable().default(null).typeError(WHOLE).integer(WHOLE).min(1, WHOLE);

const target = {
  scope: y.string<Scope>().defined(),
  target: y.string().trim().required('Enter who or what the limit is for.').when('scope', ([scope], s) => {
    if (scope === 'person') return s.matches(/^[^@\s]+@[^@\s]+$/, "Enter the person's email.");
    return scope === 'app' ? s.max(60, 'Enter the app or portal id, e.g. crm.') : s;
  }),
};
const none = y.number().nullable().default(null).transform(() => null);
/** What can be done about a limit, each with its own form. */
export const limitSchemas = {
  set: y.object({
    ...target,
    limitUsd: usd(0).nullable().default(null).when('unlimited', { is: true, then: () => none }),
    limitTokens: tokens.when('unlimited', { is: true, then: () => none }),
    unlimited: y.boolean().defined(), note,
  }),
  extra: y.object({ ...target, amountUsd: usd(0.01).required('Enter an amount.'), note }),
  block: y.object({ ...target, note }),
  reset: y.object(target),
};

/** The monthly budget of the whole organization; empty takes it away. */
export const budgetSchema = y.object({ limitUsd: usd(0).nullable().default(null), warnPercent: rules.whole(1, 99, 'Enter a whole number from 1 to 99.') });

export const requestSchema = y.object({
  amountUsd: y.number().typeError('Enter an amount in USD').required('Enter an amount in USD').min(0.01, 'Enter at least 0.01 USD').max(MAX_USD, `The most you can ask for is ${MAX_USD} USD`),
  reason: y.string().trim().required('Say what you need it for in at least 10 characters').min(10, 'Say what you need it for in at least 10 characters').max(500),
});

export const decisionSchema = y.object({
  answer: y.string<'give' | 'decline'>().defined(),
  amountUsd: y.number().when('answer', { is: 'give', then: () => usd(0.01).required('Enter a number.'), otherwise: (s) => s.transform(() => undefined) }),
  mode: y.string<'this-period' | 'always'>().defined(),
  note: note.when('answer', { is: 'decline', then: (s) => s.required('Say why you decline.') }),
});

const EMAILS = 'Enter email addresses separated by commas.';
export const settingsSchema = y.object({
  enabled: y.boolean().defined(),
  period: y.string().defined(),
  defaultPersonUsd: usd(0).required('Enter an amount.'),
  defaultPersonTokens: tokens,
  defaultChannelUsd: usd(0).required('Enter an amount.'),
  exemptFeatures: list(/[\s,]+/),
  emailAdmins: y.boolean().defined(),
  emailPeople: y.boolean().defined(),
  alertEmails: list(/[\s,]+/).test('emails', EMAILS, (all) => all.every((e) => /^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(e))),
  utcOffsetMinutes: rules.whole(-720, 840, 'Enter minutes from UTC between -720 and 840, e.g. 330 for India.'),
  keepCallsDays: rules.whole(35, 730, 'Enter a whole number of days from 35 to 730.'),
  keepTexts: y.boolean().defined(),
});

/** A prompt of the library. A new one for an AI feature needs the key it is found by; the key of an old one stays. */
export const promptSchema = (isNew: boolean) => y.object({
  title: rules.text(200).required('Give it a title.'),
  kind: y.string().defined(),
  key: y.string().trim().nullable().defined()
    .transform((key: string) => key || null)
    .matches(/^[a-z][a-z0-9_.-]{1,63}$/, 'Use lowercase letters, digits, dots, dashes or underscores.')
    .when('kind', ([kind], s) => (isNew && kind === 'feature' ? s.required('Give the key the AI feature reads it by.') : s)),
  role: y.string().defined(),
  category: y.string().defined(),
  description: rules.text(2000),
  model: rules.text(120),
  status: y.string().defined(),
  tags: list(/,/),
  prompt: rules.text(20000).required('Write the prompt.'),
});

const price = y.number().typeError('Enter a number').required('Enter a number').min(0, 'Cannot be negative');
/** A rate card: USD per million tokens. */
export const rateSchema = y.object({ model: rules.text(120).required('Model is required'), provider: y.string().defined(), inputPer1m: price, outputPer1m: price });

const pointsOf = (text: string) => text.split('\n').map((l) => l.trim()).filter(Boolean);
/** A picture to have checked. */
export const pictureSchema = y.object({
  image: y.array(y.mixed<{ id: string; name: string; mime: string; size: number }>().defined()).defined().min(1, 'Choose a picture.'),
  folder: rules.text(200),
});
/** The upload notice people see, and the prompt the image check uses. */
export const monitoringSchema = y.object({
  autoCheck: y.boolean().defined(),
  chipEnabled: y.boolean().defined(),
  chipLabel: rules.text(80),
  dialogTitle: rules.text(160),
  dialogIntro: rules.text(1000),
  dialogPoints: y.string().defined()
    .test('count', 'Use 12 points at most.', (s) => pointsOf(s).length <= 12)
    .test('length', 'Keep each point to 300 characters.', (s) => pointsOf(s).every((l) => l.length <= 300)),
  dialogFootnote: rules.text(500),
  dismissLabel: rules.text(60),
  scanModel: rules.textOrNull(120),
  imagePromptText: rules.text(20000).required('Write the prompt the image check uses.').min(20),
});

export const flowSchema = y.object({ name: rules.text(120).required('Name the flow'), channel: y.string<Channel>().defined(), description: rules.textOrNull(1000) });

export const testSchema = y.object({
  contactName: rules.text(120),
  contactEmail: rules.email(),
  contactPhone: y.string().trim().defined(),
  subject: y.string().trim().defined(),
  text: rules.text(4000).required('Write the test message.'),
  replies: list(/\n/),
});

export const runChatSchema = y.object({ contactName: rules.text(120), contactPhone: y.string().trim().required("Enter the contact's WhatsApp number."), text: rules.text(4000) });

export const runSchema = y.object({ contactName: rules.text(120), contactEmail: rules.email().required('Enter an email address.'), text: rules.text(4000) });

export const testModeSchema = y.object({ testMode: y.boolean().defined(), testContacts: list(/\n/).max(50, 'List 50 contacts at most.') });
