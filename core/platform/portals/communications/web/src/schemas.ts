/**
 * The forms' rules: the same patterns, limits and messages the portal definition and the Communications server
 * check, so a save they would refuse is caught here first.
 */
import { dates, rules, y } from '@dashapp/platform-ui';
import type { PreferenceChannel } from './api.ts';

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
/** The longest text a long field keeps. */
export const LONG_MAX = 10_000;

const templateName = rules.text(120).min(2, 'Give the template a name of at least 2 characters').matches(/^[a-z0-9_]+$/, 'Use lowercase letters, digits and underscores (e.g. welcome_email)');
const subject = rules.text(300).min(2, 'Write a subject of at least 2 characters');
/** Exactly one address: the server refuses lists and blanks with the same words. */
const oneEmail = (message: string) => y.string().trim().default('').test('one', message, (v) => !/[,;]/.test(v) && EMAIL.test(v));

export const whatsappTemplateSchema = y.object({ name: templateName, description: rules.text(300), category: rules.text().required('Choose a category') });
export const templateSchema = whatsappTemplateSchema.shape({ subject });

export const editorSchema = y.object({
  subject, body: rules.text(LONG_MAX).required('Write the email body'), footerNote: rules.text(500), fragment: rules.textOrNull(), active: y.boolean().defined(),
  // The JSON of its blocks; empty when the body is written in HTML.
  design: y.string().defined(),
  // Its MJML; empty when it is not written in it.
  mjml: y.string().defined().max(20_000, 'The MJML is too long').test('some', 'Write the MJML', (v) => v === '' || v.trim() !== ''), samples: y.mixed<Record<string, string>>().defined(),
});

export const testSchema = y.object({ to: oneEmail('Enter one valid email address to send the test to') });

export const newFragmentSchema = y.object({
  name: rules.text(120).min(2, 'Give the fragment a name of at least 2 characters'),
  key: y.string().trim().default('').matches(/^[a-z0-9]+(?:[-_][a-z0-9]+)*$/, 'Use lowercase letters and digits, joined by - or _ (e.g. main-header)'),
});
export const fragmentSchema = newFragmentSchema.shape({ description: y.string().trim().default(''), header: y.string().default('').max(LONG_MAX), footer: y.string().default('').max(LONG_MAX), active: y.boolean().defined() });

/** Categories a person can see on their preferences; the last four go out whatever the preference says. */
export const OPTIONAL = ['marketing', 'service', 'notification', 'support'] as const;
export const REQUIRED = ['authentication', 'billing', 'legal', 'transactional'] as const;

export const lookupSchema = y.object({ email: oneEmail('Enter one valid email address').lowercase() });
export const preferenceSchema = y.object({
  email: oneEmail('Enter one valid email address'),
  channel: y.string<PreferenceChannel>().defined(),
  phone: y.string().trim().default('').when('channel', { is: 'email', otherwise: (s) => s.test('phone', 'Enter the number this is about', (v) => /^0*[1-9]\d{6,14}$/.test(v.replace(/\D/g, ''))) }),
  name: rules.text(),
  category: y.string().required('Choose a category').when('subscribed', {
    is: false, then: (s) => s.oneOf(OPTIONAL, 'This kind of email is sent whatever the preference says, so it cannot be switched off'),
  }),
  subscribed: y.boolean().defined(),
  origin: y.string().defined(),
  reason: rules.text(),
  ref: rules.text(),
  note: rules.text(2000),
  confirm: y.boolean().defined(),
});

/** The widest OTP analytics window, in days after the first. */
export const OTP_MAX_DAYS = 31;

export const otpWindowSchema = (today: string) =>
  y.object({
    start: rules.day().required('Choose the first day').when('end', ([end], s) => (dates.isDay(end)
      ? s.test('order', 'The first day must be on or before the last', (v) => v <= end).test('width', `Choose a window of at most ${OTP_MAX_DAYS} days`, (v) => v > end || dates.calendarDays(v, end) - 1 <= OTP_MAX_DAYS)
      : s)),
    end: rules.day().required('Choose the last day').test('future', 'The last day cannot be in the future', (v) => v <= today),
  });

/** The least and the most of each code rule (otp.rs). */
export const CODE_LIMITS = { length: [4, 8], minutes: [2, 30], wait: [15, 600], tries: [3, 10], resends: [0, 5], perHour: [1, 10] } as const;

export const codeRulesSchema = y.object({
  length: rules.whole(...CODE_LIMITS.length), minutes: rules.whole(...CODE_LIMITS.minutes), wait: rules.whole(...CODE_LIMITS.wait),
  tries: rules.whole(...CODE_LIMITS.tries), resends: rules.whole(...CODE_LIMITS.resends), perHour: rules.whole(...CODE_LIMITS.perHour),
  template: rules.text(120),
  templateLanguage: rules.text(10).matches(/^[A-Za-z_-]*$/, 'Use a language code, for example en or en_US'),
});

export const sendCodeSchema = y.object({
  channel: y.string().defined(),
  identifier: y.string().trim().default('').when('channel', {
    is: 'email',
    then: () => oneEmail('Enter one valid email address'),
    otherwise: (s) => s.test('phone', 'Enter one phone number with its country code', (v) => /^[\d\s().+-]+$/.test(v) && /^0*[1-9]\d{6,14}$/.test(v.replace(/\D/g, ''))),
  }),
  purpose: rules.text(120),
});

export const newMailboxSchema = y.object({ like: y.string().defined().required('Choose a connection'), name: rules.text(60).required('Give it a name') });

/** Slack takes letters of every alphabet, digits, - and _. */
const slackName = y.string().transform((v: string) => v.replace(/^\s*#/, '')).trim().lowercase().default('').matches(/^[\p{L}\p{N}_-]{1,80}$/u, 'Slack channel names are lowercase letters, digits, - and _ (at most 80)');

export const slackNameSchema = y.object({ name: slackName });
export const slackTopicSchema = y.object({ topic: rules.text(250) });
export const slackNewSchema = y.object({ name: slackName, topic: rules.text(250), private: y.boolean().defined() });
export const slackInviteSchema = y.object({
  emails: y.string().trim().default('').required('Enter at least one email address')
    .test('emails', 'Enter email addresses with commas between them', (v) => v.split(/[\s,;]+/).filter(Boolean).every((e) => EMAIL.test(e)))
    .test('many', 'Invite at most 20 people at once', (v) => v.split(/[\s,;]+/).length <= 20),
});

export const slackChannelSchema = y.object({
  name: slackName,
  channelId: rules.text(40),
  purpose: rules.text(250),
  private: y.boolean().defined(),
});

const NUMBER = /^0*[1-9]\d{6,14}$/;
const numbersOf = (v: string) => v.split(/[,;\n]+/).map((n) => n.trim()).filter(Boolean);

/** What is switched on has to be complete; a draft may wait for its template. */
const media = y.string().trim().default('').matches(/^(https:\/\/\S+)?$/i, 'Enter the https address of the file');

export const readySchema = y.object({ connection: y.string().defined().required('Choose a WhatsApp connection'), picture: media });

export const scenarioSchema = y.object({
  name: rules.text(120).required('Give it a name'),
  event: y.string().defined().required('Choose what starts it'),
  enabled: y.boolean().defined(),
  template: y.string().defined().when('enabled', { is: true, then: (s) => s.required('Choose an approved template') }),
  vars: y.mixed<Record<string, string>>().defined(),
  mediaUrl: media,
  audience: y.string().defined(),
  numbers: y.string().trim().default('').when(['audience', 'enabled'], {
    is: (audience: string, enabled: boolean) => audience === 'team' && enabled,
    then: (s) => s.test('numbers', 'Enter 1 to 10 numbers with their country code', (v) => {
      const all = numbersOf(v);
      return all.length > 0 && all.length <= 10 && all.every((n) => NUMBER.test(n.replace(/\D/g, '')));
    }),
  }),
});

export const slackMessageSchema = y.object({ text: rules.text(4000).required('Write a message') });
const isLayout = (raw: string) => {
  try {
    const given = JSON.parse(raw) as { blocks?: unknown } | null;
    const list = given?.blocks ?? given;
    return Array.isArray(list) && list.length > 0 && list.length <= 50;
  } catch {
    return false;
  }
};
/** A new message: also its look. */
export const slackPostSchema = slackMessageSchema.shape({
  senderName: rules.text(80),
  senderIcon: rules.text(510).matches(/^(:[a-z0-9_+-]{1,60}:|https:\/\/\S{3,500})?$/, 'An emoji such as :bell:, or an https address'),
  layout: y.string().trim().default('').max(LONG_MAX).test('layout', 'Not a layout of Slack: copy it whole from the Block Kit Builder', (v) => !v || isLayout(v)),
});

const CLOCK = /^([01]\d|2[0-3]):[0-5]\d$/;
const clock = (message: string) => y.string().trim().required(message).matches(CLOCK, message);
const minutesOf = (v: string) => Number(v.slice(0, 2)) * 60 + Number(v.slice(3));

/** The warm-up plan: the same limits the server checks (server/src/warmup/settings.rs). */
export const warmupPlanSchema = y.object({
  startPerDay: rules.whole(1, 100, 'Start with 1 to 100 emails a day.'),
  rampPerDay: rules.whole(0, 10, 'Add 0 to 10 emails a day.'),
  maxPerDay: rules.whole(1, 100, 'Use 1 to 100 emails a day.').when('startPerDay', ([start], s) => s.min(Number(start) || 1, 'The most a day cannot be below the number to start with.')),
  replyRate: rules.whole(0, 100, 'The reply rate is a percentage, 0 to 100.'),
  weekdaysOnly: y.boolean().defined(),
  windowStart: clock('Use a time like 09:00.'),
  windowEnd: clock('Use a time like 19:00.').when('windowStart', ([start], s) => s.test('after', 'The window must end after it starts.', (v = '') => !CLOCK.test(start as string) || !CLOCK.test(v) || minutesOf(v) > minutesOf(start as string))),
  timezone: y.string().trim().required('Choose a time zone.'),
  label: y.string().trim().required('The Gmail label needs 2 to 40 characters.').min(2, 'The Gmail label needs 2 to 40 characters.').max(40, 'The Gmail label needs 2 to 40 characters.'),
  languages: y.array(y.string().defined()).min(1, 'Choose at least one language.').defined(),
  pauseFailureRate: rules.whole(1, 50, 'Pause between 1% and 50% failed sends.'),
});

/** A mailbox's own limits; empty follows the plan. */
export const warmupLimitsSchema = y.object({
  maxPerDay: rules.whole(0, 100, 'Use 0 to 100 emails a day, or leave it empty.').notRequired().nullable().default(null),
  replyRate: rules.whole(0, 100, 'The reply rate is a percentage, 0 to 100.').notRequired().nullable().default(null),
  languages: y.array(y.string().defined()).defined(),
});

export const warmupJoinSchema = y.object({
  kind: y.string<'gmail' | 'smtp'>().oneOf(['gmail', 'smtp']).defined(),
  connection: y.string().trim().required('Choose a mailbox.'),
});
