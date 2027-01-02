/**
 * The forms' rules: the same limits and messages the Marketing server checks, so a request it would refuse is caught
 * here first.
 */
import { rules, y } from '@dashapp/platform-ui';
import type { Group } from './api.ts';
import type { PostSettings } from './planner/api.ts';
import { groupsProblem } from './filters.ts';

// ---- Campaigns ----
type Text = ReturnType<typeof rules.text>;
/** A field checked only while another one, `key`, has the value `is`. */
const whenIs = (key: string, is: string, checked: Text) => y.string().default('').when(key, ([v], plain) => (v === is ? checked : plain));
const only = (channel: string, checked: Text) => whenIs('channel', channel, checked);
const written = (v: string | undefined) => String(v).replace(/<[^>]*>|&nbsp;|\s/g, '') !== '' || /<img/i.test(String(v));
const media = () => rules.url().matches(/^https:/, { message: 'Use an address that starts with https://', excludeEmptyString: true });
// ---- Emails made of blocks ----
const colourOf = () => y.string().matches(/^#[0-9a-f]{6}$/i, 'Pick a colour, like #1565c0');
const needed = (kinds: string[], rule: Text, message: string) => y.string().default('').when('kind', ([k], plain) => (kinds.includes(String(k)) ? rule.required(message) : plain));
const PICTURES = ['picture', 'beside'];
const leads = (v: string | undefined) => !v || /^(https?:\/\/|mailto:|tel:)\S+$/.test(v);
const blockSchema = y.object({
  kind: y.string().required(), title: needed(['title'], rules.text(200), 'Write the title'), text: needed(['text', 'beside'], rules.text(8000), 'Write the text'),
  label: needed(['button'], rules.text(60), 'Say what the button does'),
  link: needed(['button'], rules.text(2000), 'Say where the button leads').test('leads', 'Use a link that starts with https://, mailto: or tel:', (v, { parent }) => !['button', ...PICTURES].includes(parent.kind) || leads(v)),
  picture: needed(PICTURES, media(), 'Give the picture\'s address'), alt: needed(PICTURES, rules.text(200), 'Say what the picture shows'),
  align: y.string().default('left'), size: y.string().default('medium'),
});
export const themeSchema = y.object({
  logo: media(), logoAlt: rules.text(120).when('logo', ([logo], plain) => (logo ? plain.required('Say what the logo says') : plain)), logoWidth: rules.whole(40, 560), logoAlign: y.string().required(),
  background: colourOf().required(), paper: colourOf().required(), ink: colourOf().required(), accent: colourOf().required(), font: y.string().required(), round: rules.whole(0, 24), footer: rules.text(600),
});
export const mailRulesSchema = y.object({
  kinds: y.array().default([]).of(y.object({ key: y.string().default(''), label: rules.text(40).required('Give it a name') })),
  legal: y.object({ company: rules.text(300), address: rules.text(300), contact: rules.text(300), privacy: media(), website: media() }),
});
export const ownFieldsSchema = y.object({
  items: y.array().default([]).of(y.object({
    label: rules.text(60).required('Give it a name').matches(/^[^:]*$/, 'Leave out the :'),
    key: rules.text(40).matches(/^[a-z][a-z0-9_]*$/, { message: 'Use small letters, digits and _, starting with a letter', excludeEmptyString: true }),
  })),
});

export const campaignSchema = y.object({
  name: rules.text(200).required('Give the campaign a name'),
  goal: rules.textOrNull(500),
  channel: y.string().required(),
  audience: y.string().required('Pick the audience it goes to'),
  exclude: y.array().of(y.string().required()).default([]),
  kind: y.string().default(''),
  subject: only('email', rules.text(200).required('Write a subject')),
  preheader: rules.textOrNull(200),
  bodyMode: y.string(),
  body: y.string().default('').when(['channel', 'bodyMode'], ([channel, mode], plain) => (channel === 'email' && mode !== 'blocks' ? plain.test('written', 'Write the message', written).max(9000, 'Keep the message under 9,000 characters') : plain)),
  noLogo: y.boolean().default(false),
  blocks: y.array().default([]).when(['channel', 'bodyMode'], ([channel, mode], plain) => (channel === 'email' && mode === 'blocks' ? plain.of(blockSchema).min(1, 'Add at least one block') : plain)),
  template: only('whatsapp', rules.text(200).required('Name the approved template')),
  params: rules.textOrNull(5000),
  mediaUrl: media(),
  buttonLinks: y.string().trim().default('').max(3000, 'Keep the addresses of the buttons shorter'),
  scheduledAt: y.string(),
});

/** A social campaign, the posts it takes from the planner, and when they go out. */
export const socialSchema = y.object({ name: rules.text(200).required('Give the campaign a name'), goal: rules.textOrNull(500) });
export const takeSchema = y.object({ ids: y.array().of(y.string().required()).default([]).min(1, 'Pick one or more posts') });
export const timesSchema = y.object({ how: y.string().required(), at: y.string().default('').when('how', ([how], plain) => (how === 'gap' ? plain.required('Pick when the first one goes out') : plain)), gapHours: rules.whole(0, 168) });

const tests = (s: string) => s.split(/[\s,;]+/).filter(Boolean);
export const sendingSchema = y.object({
  quietOn: y.boolean(),
  quietFrom: rules.whole(0, 23), quietTo: rules.whole(0, 23), offset: rules.whole(-840, 840),
  emailPerMinute: rules.whole(1, 600), whatsappPerMinute: rules.whole(1, 600), cap: rules.whole(0, 100), capDays: rules.whole(1, 90),
  testAddresses: y.string().default('').test('many', 'Keep at most 10 test addresses', (v) => tests(v).length <= 10)
    .test('email', 'Check the addresses: one is not an email address', (v) => tests(v).every((a) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(a))),
  utm: y.boolean(), attributionDays: rules.whole(1, 90), conversionSources: y.array().of(y.string().required()).default([]),
});
export const mediaSchema = y.object({ image: media(), video: media(), document: media() });
export const priceSchema = y.object({ price: y.number().min(0, 'Enter a price from 0 to 10,000').max(10_000, 'Enter a price from 0 to 10,000').nullable().default(null) });
export const testSchema = y.object({ to: y.string().default('') });
export const approvalRulesSchema = y.object({ replies: y.boolean().required() });
export const submitSchema = y.object({ reviewer: rules.email(), note: rules.text(1000) });
export const blockedSchema = y.object({
  addresses: y.string().default('').test('any', 'Write or paste at least one address', (v) => v.trim() !== ''), why: y.string().required(), note: rules.text(500), fromFile: y.boolean().default(false),
});
export const blockedNoteSchema = y.object({ note: rules.text(500) });
export const keepSchema = y.object({ name: rules.text(120).required('Give the list a name') });

const when = (action: string, checked: Text) => whenIs('action', action, checked);
export const followUpSchema = y.object({
  group: y.string().required(), hours: rules.whole(1, 720), action: y.string().required(),
  sequence: when('sequence', rules.text().required('Pick a sequence')),
  name: when('audience', rules.text(120).required('Give the list a name')),
  title: when('notification', rules.text(120).required('Write a title')),
  body: when('notification', rules.text(500).required('Write the text')),
  link: rules.text(2000),
});
export const planSchema = y.object({
  every: rules.whole(1, 365), unit: y.string().required(), first: y.string().required('Pick the first time'), until: y.string()
    .test('after', 'It has to end after the first time', (v, { parent }) => !v || !parent.first || v > parent.first),
  newOnly: y.boolean(),
});

// ---- Website campaigns ----
const needsStart = (v: string | undefined, { parent: p }: { parent: { yearly?: boolean; startsAt?: string } }) => !p.yearly || Boolean(p.startsAt && v);
const colour = () => y.string().default('').matches(/^#[0-9a-f]{6}$/i, { message: 'Pick a colour, like #c2185b', excludeEmptyString: true });
/** The campaign a version belongs to. */
const campaignOf = (ctx: { from?: Array<{ value: unknown }> }) => ctx.from!.at(-1)!.value as { kind: string; form: { on: boolean } };
export const paths = (text: string) => text.split('\n').map((l) => l.trim()).filter(Boolean);
const pagesText = () => y.string().default('').test('paths', 'Write up to 30 paths like /sale or /shop/*, one per line', (v) => paths(v).length <= 30 && paths(v).every((p) => /^\/\S*$/.test(p)));
export const webCampaignSchema = y.object({
  name: rules.text(120).required('Give it a name'), kind: y.string().required(), startsAt: y.string().default(''),
  endsAt: y.string().default('').test('after', 'It has to end after it starts', (v, { parent }) => !v || !parent.startsAt || v > parent.startsAt)
    .test('yearly', 'A yearly one needs a start and an end within a year', needsStart),
  yearly: y.boolean().default(false),
  dates: y.array().default([]).when('yearly', ([yearly], plain) => (yearly ? plain : plain.of(y.object({
    startsAt: y.string().default('').required('Pick a day and time'),
    endsAt: y.string().default('').required('Pick a day and time').test('later', 'It has to end after it starts', (v, { parent }) => !v || !parent.startsAt || v > parent.startsAt),
  })))).test('first', 'Give the first start and end above too', (v, { parent }) => parent.yearly || v.length === 0 || Boolean(parent.startsAt && parent.endsAt)),
  pages: pagesText(), exceptPages: pagesText(), device: y.string().required(), trigger: y.string().required(),
  triggerValue: y.number().default(0).when('trigger', ([t]) => ({ delay: rules.whole(1, 600), scroll: rules.whole(1, 100) })[t as string] ?? y.number().default(0)),
  againHours: rules.whole(0, 8760), maxViews: rules.whole(0, 100), onceDone: y.boolean().default(false), priority: rules.whole(0, 100),
  variants: y.array().default([]).of(y.object({
    id: y.string().default(''), weight: rules.whole(1, 100), text: rules.text(600), buttonLabel: rules.text(40), image: media(), video: media(),
    title: rules.text(120).test('said', 'Each version needs a title or a text', (v, ctx) => Boolean(v || ctx.parent.text) || campaignOf(ctx).kind === 'look'),
    buttonLink: rules.text(2000).test('link', 'Use an https:// address or a path like /sale', (v) => !v || /^(https?:\/\/\S+|\/\S*)$/.test(v))
      .test('both', 'A button needs a label and a link', (v, ctx) => campaignOf(ctx).form.on || Boolean(v) === Boolean(ctx.parent.buttonLabel)),
    background: colour(), color: colour(),
  })),
  form: y.object({
    on: y.boolean().default(false), askName: y.boolean().default(false), askPhone: y.boolean().default(false), askMessage: y.boolean().default(false),
    consent: rules.text(400).when('on', ([on], plain) => (on ? plain.required('Say what people agree to') : plain)), thanks: rules.text(300),
  }),
  accent: colour(), winner: y.string().default(''), effect: y.string().default(''), logo: media(),
  countdown: y.boolean().default(false).test('end', 'A countdown needs the day it ends', (v, { parent }) => !v || Boolean(parent.endsAt)),
  place: rules.text(60).when('kind', ([kind], plain) => (kind === 'banner' ? plain.required('Say where it goes').matches(/^[a-z][\w-]*$/i, 'Letters, digits, - and _, with a letter first') : plain)),
});
export const safetySchema = y.object({
  off: y.boolean().default(false), maxPerVisit: rules.whole(1, 5),
  reason: rules.text(300).when('off', ([off], plain) => (off ? plain.min(3, 'Say why, so your team knows').required('Say why, so your team knows') : plain)),
});
export const visitSchema = y.object({
  page: rules.text(500).default('/').test('path', 'Write a path like / or /sale', (v) => /^\/\S*$/.test(v)), device: y.string().required(), at: y.string().default(''), closed: y.array().of(y.string().required()).default([]),
});

// ---- Links ----
export const SOURCES: Array<[string, string]> = [
  ['direct', 'Direct'], ['instagram', 'Instagram'], ['facebook', 'Facebook'], ['threads', 'Threads'], ['whatsapp', 'WhatsApp'],
  ['x-twitter', 'X (Twitter)'], ['linkedin', 'LinkedIn'], ['youtube', 'YouTube'], ['telegram', 'Telegram'], ['email', 'Email'],
  ['sms', 'SMS'], ['google-search', 'Google Search'], ['google-ads', 'Google Ads'], ['qr-code', 'QR code'], ['reddit', 'Reddit'],
  ['discord', 'Discord'], ['influencer', 'Influencer'], ['affiliate', 'Affiliate'], ['referral-partner', 'Referral partner'], ['other', 'Other'],
];
export const MEDIUMS: Array<[string, string]> = [
  ['social', 'Social'], ['organic-social', 'Organic social'], ['paid-social', 'Paid social'], ['email', 'Email'], ['messaging', 'Messaging'],
  ['cpc', 'Cost per click'], ['display', 'Display'], ['search', 'Search'], ['organic-search', 'Organic search'], ['referral', 'Referral'],
  ['affiliate', 'Affiliate'], ['influencer', 'Influencer'], ['qr-code', 'QR code'], ['push-notification', 'Push notification'], ['sms', 'SMS'],
  ['banner', 'Banner'], ['video', 'Video'], ['display-ad', 'Display ad'], ['in-app', 'In-app'], ['direct', 'Direct'], ['other', 'Other'],
];
const CUSTOM_CODE = /^[a-z0-9]+(-[a-z0-9]+)*$/;
const other = (key: string, message: string) => whenIs(key, 'other', rules.text(60).required(message));

export const linkSchema = y.object({
  label: rules.text(120).required('Label must be at least 3 characters').min(3, 'Label must be at least 3 characters'),
  destination: rules.url().required('Destination is required'),
  channel: y.string().required('Pick where this link is going'), channelOther: other('channel', 'Say what the channel is'),
  medium: y.string().required('Pick a medium'), mediumOther: other('medium', 'Say what the medium is'),
  campaign: y.string().default(''), previewTitle: rules.text(120), previewDescription: rules.text(300), previewImage: media(),
  code: rules.text(40).test('path', 'Use 3 to 40 lowercase letters, digits and single hyphens for the link path', (v) => !v || (v.length >= 3 && CUSTOM_CODE.test(v))),
});

const domains = () => y.string().default('').test('lines', 'One domain per line, with no spaces', (v) => v.split('\n').every((l) => !l.trim().includes(' ')));
export const policySchema = y.object({ retentionDays: rules.whole(30, 1095), blockedDomains: domains(), ownDomains: domains(), honourConsent: y.boolean().default(true) });

// ---- Coupons ----
const uses = () => y.number().integer().min(1, 'Must be at least 1').nullable().default(null);
export const couponSchema = y.object({
  code: y.string().trim().uppercase().default('').matches(/^[A-Z0-9][A-Z0-9_-]{2,29}$/, 'Code must be 3-30 chars: A-Z, 0-9, - or _'),
  description: rules.textOrNull(500),
  discountPct: y.number().required('Discount must be a number').min(1, 'Minimum 1%').max(100, 'Maximum 100%'),
  minOrder: rules.money().nullable().default(null), maxUses: uses(), perUserLimit: uses(),
  validFrom: rules.textOrNull(10),
  validUntil: rules.textOrNull(10).test('after', 'The coupon must end on or after the day it starts', (v, { parent }) => !v || !parent.validFrom || v >= parent.validFrom),
  active: y.boolean().default(true),
});
export const quoteSchema = y.object({ code: rules.text(40).required('Enter a code.'), amount: rules.money().required('Enter the order amount.') });

// ---- Sequences ----
export const MAX_STEPS = 20;
const days = 'Enter a whole number of days from 1 to 60.';
const limit = 'Enter a whole number from 1 to 500.';
/** A field only some kinds of step have; another kind leaves it out. */
const stepText = (kinds: string[], checked: Text) => y.string().when('kind', ([kind], plain) => (kinds.includes(kind as string) ? checked : plain.strip()));
const stepSchema = y.object({
  kind: y.string<'email' | 'whatsapp' | 'task' | 'wait'>().required(),
  subject: stepText(['email'], rules.text(150).required('Write the subject.')),
  body: stepText(['email', 'task'], rules.text(4000).required('Write the message.')),
  template: stepText(['whatsapp'], rules.text().required('Pick a template.')),
  // Written one a line.
  params: y.array().of(y.string().default('').max(200)).max(10).transform((_, typed: string) => (typed ? typed.split('\n') : []))
    .when('kind', ([kind], plain) => (kind === 'whatsapp' ? plain.default([]) : plain.strip())),
  waitDays: y.number().when('kind', ([kind], plain) => (kind === 'wait' ? rules.whole(1, 60, days) : plain.strip())),
});
export const sequenceSchema = y.object({
  name: rules.text(80).required('Give the sequence a name.'),
  description: rules.textOrNull(500),
  steps: y.array().of(stepSchema).default([]).min(1, 'Add at least one step.').max(MAX_STEPS)
    .test('end', 'A sequence cannot end with a wait.', (steps) => steps.at(-1)?.kind !== 'wait'),
  dailyLimit: rules.whole(1, 500, limit), quietStart: rules.whole(0, 23), quietEnd: rules.whole(0, 23), stopOnReply: y.boolean().default(true),
});
export const enrollSchema = y.object({ audience: y.string().default(''), stage: y.string().required(), city: rules.text(120) });
/** Work at a network by hand: what, where, and how. */
export const toDoSchema = y.object({
  title: rules.text(200).required('Say what is to do'), steps: rules.text(5000), link: rules.url(), channel: y.string().default(''), assignee: rules.text(200).required('Pick who does it'), due: y.string().default(''),
});
export const noteSchema = y.object({ note: rules.text(500) });

// ---- Audiences ----
const listName = () => rules.text(120).required('Give the list a name');
export const copySchema = y.object({ name: listName() });
export const audienceSchema = y.object({
  kind: y.string().required(), match: y.string().required(), mode: y.string().required(),
  groups: y.mixed<Group[]>().required().test('finished', (groups, ctx) => {
    const problem = ctx.parent.kind === 'list' ? null : groupsProblem(groups);
    return problem === null || ctx.createError({ message: problem });
  }),
  name: listName(), description: rules.textOrNull(500), owner: rules.text().required('Pick who owns this list'),
});
export const moveToSchema = y.object({ list: y.string().default('').required('Pick the list they go to'), stay: y.boolean().default(false) });
export const peopleSchema = y.object({ people: y.array().of(y.string().required()).default([]).min(1, 'Select at least one person to add') });

// ---- Social ----
export const REPLY_LIMITS: Record<string, [number, string]> = {
  instagram: [2200, 'Instagram'], facebook: [8000, 'Facebook'], threads: [500, 'Threads'], youtube: [10000, 'YouTube'], linkedin: [1250, 'LinkedIn'], x: [280, 'X'],
};
export function replySchema(network: string) {
  const [max, name] = REPLY_LIMITS[network] ?? [2200, 'this network'];
  return y.object({
    private: y.boolean().default(false),
    text: y.string().trim().default('').required('Write the reply first.')
      .when('private', ([alone], s) => (alone ? s.max(1000, 'A direct message is at most 1000 characters.') : s.max(max, `A reply on ${name} is at most ${max} characters.`))),
  });
}
const PLACES = ['name', 'first_name', 'handle', 'business'];
/** The first placeholder of a text that nothing fills in; '' when all is well. */
const unknownPlace = (v: string) => v.split('{').slice(1).map((p) => p.split('}')[0]!.trim()).find((p) => !PLACES.includes(p)) ?? '';
const message = (max: number) => y.string().trim().default('').max(max, `Use at most ${max} characters.`)
  .test('places', ({ value }) => `Nothing fills in {${unknownPlace(String(value))}}: write it out`, (v) => !unknownPlace(v));
export const messageSchema = (max: number) => y.object({
  picture: media(), track: y.boolean().default(false),
  text: message(max).test('some', 'Write the message first.', (v, { parent }) => v !== '' || Boolean(parent.picture)),
});
const handOver = { need: rules.text(2000), pass_on: y.boolean().default(false) };
export const personSchema = y.object({ name: rules.text(120).required('Write their name'), email: rules.email(), phone: rules.text(20), company: rules.text(120), city: rules.text(120), ...handOver });
export const tieSchema = y.object({ contact: y.string().default('').required('Pick the contact'), ...handOver });
export const periodSchema = y.object({
  from: rules.day().required('Pick the first day'), account: y.string().default(''),
  to: rules.day().required('Pick the last day').test('after', 'The last day cannot be before the first', (v, { parent }) => !parent.from || v >= parent.from)
    .test('long', 'Pick at most three months', (v, { parent }) => !parent.from || new Date(v).getTime() - new Date(parent.from as string).getTime() <= 92 * 864e5),
});
export const placeSchema = y.object({ place: rules.text(200).required('Write a name or an address') });
export const hashtagSchema = y.object({
  tag: y.string().trim().default('').transform((v: string) => v.replace(/^#/, '')).required('Write a hashtag').max(100)
    .matches(/^[\p{L}\p{N}_]+$/u, 'Write one hashtag, without spaces or signs'),
  account: y.string().default(''),
});
export const savedReplySchema = y.object({
  title: rules.text(80).required('Give it a name'), picture: media(),
  text: message(1000).test('some', 'Write the answer', (v, { parent }) => v !== '' || Boolean(parent.picture)),
});
const fewWords = () => y.array().of(y.string().required().max(40, 'Keep a word under 40 characters')).default([]);
export const ruleSchema = y.object({
  name: rules.text(80).required('Give the rule a name'), on: y.boolean(), trigger: y.string().required(),
  any: y.boolean(), posts: y.array().of(y.string().required()).default([]),
  words: fewWords().max(20, 'Use at most 20 words').when(['trigger', 'any'], ([t, any], s) => (t === 'welcome' || (t === 'comment' && any) ? s : s.min(1, 'Write at least one word'))),
  exact: y.boolean(), action: y.string().required(), text: message(1000).required('Write the answer'),
  link: y.string().default('').max(500, 'Keep the address under 500 characters').matches(/^(https:\/\/[^\s{}]+)?$/, 'Give an https address'), public: rules.text(500),
  accounts: y.array().of(y.string().required()).default([]), approve: y.boolean(),
});
export const automationSchema = y.object({
  read: y.boolean(), answer: y.boolean().default(false), rules: y.boolean().default(false), approve: y.boolean(), hide: y.boolean(), answerChats: y.boolean().default(false), followUp: y.boolean().default(false), quietOn: y.boolean(), late: y.boolean(),
  accounts: y.array().of(y.string().required()).default([])
    .test('some', 'Pick the accounts automatic answers are for', (v, { parent }) => v.length > 0 || !(parent.answer || parent.rules || parent.answerChats || parent.followUp)),
  sentiments: y.array().of(y.string().required()).default([]).test('some', 'Pick which comments AI answers', (v, { parent }) => v.length > 0 || !parent.answer),
  daily: rules.whole(1, 500), gap: rules.whole(1, 168), maxAge: rules.whole(1, 168), delay: rules.whole(0, 240),
  quietFrom: rules.whole(0, 23), quietTo: rules.whole(0, 23), offset: rules.whole(-840, 840),
  hold: fewWords().max(40, 'Use at most 40 words'), stop: fewWords().max(40, 'Use at most 40 words'), guidelines: rules.text(2000),
  chatHours: y.string().required(), chatFrom: rules.whole(0, 23),
  chatTo: rules.whole(0, 23).test('other', 'Pick another hour than the first', (v, { parent }) => parent.chatHours === 'always' || Number(v) !== Number(parent.chatFrom)),
  tone: rules.text(200), language: y.string().default(''), knowledge: rules.text(6000), assistantLine: rules.text(200), pauseChats: y.boolean().default(true),
  closeAfter: rules.whole(0, 90), followAfter: rules.whole(1, 20, 'Wait 1 to 20 hours'), followText: message(1000).when('followUp', ([on], s) => (on ? s.required('Write what it says') : s)),
});

const shift = 'Enter a whole number other than 0, within one year.';
const MINUTES: Record<string, number> = { days: 1440, hours: 60, minutes: 1 };
/** How far posts move: a whole number, not 0 and within a year. */
const far = () => y.number().required(shift).integer(shift).test('within', shift, (n, { parent }) => n !== 0 && Math.abs(n) * MINUTES[parent.unit as string]! <= 365 * 1440);
export const moveSchema = y.object({
  how: y.string<'time' | 'shift'>().required(),
  to: whenIs('how', 'time', y.string().default('').test('future', 'Pick a time in the future.', (v) => Boolean(v) && new Date(v).getTime() >= Date.now() - 60_000)),
  amount: y.number().default(0).when('how', ([how], plain) => (how === 'shift' ? far() : plain)), unit: y.string().required(),
});

export const decisionSchema = y.object({
  decision: y.string().required(), note: rules.text(1000).when('decision', ([d], plain) => (d === 'approved' ? plain : plain.required('Add a note so the requester knows why.'))),
});

// ---- The planner ----
const names = () => y.array().of(y.string().required()).default([]);
export const bulkSchemas = {
  schedule: y.object({ at: y.string().required('Pick when the first one goes out'), gap: y.number().required('Enter the hours between two posts').min(0).max(8760) }),
  shift: y.object({ amount: far(), unit: y.string().required() }),
  labels: y.object({ add: names().test('any', 'Pick a label to add or to take off', (v, { parent }) => v.length + (parent.remove as string[]).length > 0), remove: names() }),
};
export const reasonSchema = y.object({ reason: rules.text(500) });
export const plannerSchema = y.object({
  approvalRequired: y.boolean().default(false), voice: rules.text(1000), minScore: rules.whole(0, 100), autoCheck: y.boolean().default(false), parameters: y.string().default(''), labels: y.string().default(''), labelColors: y.mixed<Record<string, string>>().default({}),
  goals: y.mixed<Record<string, string>>().required().test('whole', 'Enter whole numbers from 0 to 100', (goals) => Object.values(goals).every((g) => /^(100|\d{0,2})$/.test(String(g).trim()))),
  times: y.array().of(y.object({ weekday: rules.whole(1, 7), time: y.string().required('Pick a time'), network: y.string().default('') })).default([]),
  hashtagGroups: y.array().of(y.object({ name: rules.text(60).required('Name the group'), tags: rules.text(2000).required('Write the hashtags') })).default([]),
});
export const ideasSchema = y.object({ topic: rules.text(1000).required('Say what it is about'), count: rules.whole(1, 10) });
export const handSchema = y.object({ assignee: y.string().default('').required('Pick who publishes it'), due: rules.day(), note: rules.text(1000) });
export const postedSchema = y.object({ url: rules.url().required('Paste the post\'s full https:// link') });
export const composeSchema = y.object({
  title: y.string().default(''), text: y.string().default(''), brief: y.string().default(''), targets: names().min(1, 'Pick where it goes'), labels: names(),
  media: rules.text(2000), more: y.string().default(''), alt: rules.text(1000), collaborators: y.array().of(y.string().required()).default([]).max(3, 'Name at most 3 accounts'), comment: rules.text(10_000), link: rules.url(), campaign: y.string().default(''), action: y.string().default(''),
  at: y.string().default('').when('action', ([action], plain) => (action === 'schedule' ? plain.required('Pick a day and time') : plain)),
  captions: y.mixed<Record<string, string>>().default({}), formats: y.mixed<Record<string, string>>().default({}),
  settings: y.mixed<PostSettings>().required(),
});

// ---- Competitors ----
export const competitorSchema = y.object({
  name: rules.text(120).required('Give the name'), status: y.string().required(), category: rules.text(120), website: rules.text(500), place: rules.text(200), note: rules.text(2000),
  accounts: y.array().of(y.object({ network: y.string().required(), handle: rules.text(200).required('Write the account') })).default([]),
});
const figure = (most: number) => y.number().min(0).max(most);
export const figuresSchema = y.object({
  network: y.string().required(), day: rules.day().required('Pick the day'), followers: figure(1e10), engagement: figure(1000), postsPerWeek: figure(1000), rating: figure(5), reviews: figure(1e9),
});
export const setupSchema = y.object({
  weights: y.mixed<Record<string, number>>().required().test('some', 'At least one part has to count.', (w) => Object.values(w).some((n) => n > 0)),
  auto: y.boolean().default(true), refreshDays: rules.whole(1, 30), what: rules.text(120), area: rules.text(120),
});
export const searchSchema = y.object({ what: rules.text(120).required('Say what to look for'), area: rules.text(120) });
export const lookupSchema = y.object({
  network: y.string().required('Pick a network'), username: rules.text(300).required('Give a handle, or the address of a profile'), place: rules.text(80), refresh: y.boolean().default(false),
});
export const taskSchema = y.object({ assignee: y.string().default('').required('Pick who does it'), dueDate: rules.day() });

// ---- The media library ----
const fileTags = () => y.array().of(y.string().required().max(40, 'Keep a tag under 40 characters')).default([]);
const inFolder = { folder: y.string().default('') };
const aboutFile = { ...inFolder, tags: fileTags(), altText: rules.text(1000), kind: y.string().required() };
export const folderSchema = y.object({ ...inFolder, name: rules.text(60).required('Give the folder a name').matches(/^[^/]*$/, 'Leave out the slash') });
export const placeInSchema = y.object(inFolder);
export const fileSchema = y.object({
  ...aboutFile, name: rules.text(80).required('Give the file a name'),
  address: media().when('kind', ([kind], s) => (kind === 'video' ? s.required('Give the video\'s address') : s)),
});
export const importSchema = y.object({ ...aboutFile, name: rules.text(80), url: media().required('Paste the address of the file') });

// ---- Studio ----
export const SIZES: Record<string, { label: string; width: number; height: number; hint: string }> = {
  portrait: { label: 'Portrait', width: 1080, height: 1350, hint: 'Instagram and Facebook feed, 4:5' },
  square: { label: 'Square', width: 1080, height: 1080, hint: 'Any feed, 1:1' },
  story: { label: 'Story', width: 1080, height: 1920, hint: 'Stories and reels covers, 9:16' },
  landscape: { label: 'Landscape', width: 1200, height: 628, hint: 'Link previews, LinkedIn and X' },
};
export const bannerSchema = y.object({
  name: rules.text(80).required('Give the banner a name.'), headline: rules.text(60).required('Write the headline.'), ctaText: rules.textOrNull(18),
  size: y.string().required(), style: y.string().required(), status: y.string().required(),
  background: rules.textOrNull(), photo: rules.textOrNull(), logo: rules.textOrNull(), logo2: rules.textOrNull(), logo3: rules.textOrNull(), sticker: rules.textOrNull(),
  placement: y.string().required(), textAt: y.string().required(), campaign: rules.textOrNull(), everySize: y.boolean().required(),
});

// ---- Preferences and notifications ----
export const preferenceSchema = y.object({ email: rules.email().required('Enter the email address.'), category: y.string().required(), enabled: y.boolean().required(), reason: rules.text(500) });
export const reachSchema = y.object({ audience: y.string().default(''), platform: y.string().required() });
export const pushTestSchema = y.object({ notification: y.string().default('').required('Pick a push notification'), to: y.string().default('') });

// ---- Agents ----
export const agentSchema = y.object({
  name: rules.text(120).required('Give it a name'),
  goal: rules.text(1500).required('Say what it works for, in up to 1,500 characters'),
  can: y.array().of(y.string().required()).default([]).min(1, 'Pick what it may do'),
  networks: y.array().of(y.string().required()).default([]).when('can', ([can], plain) => ((can as string[]).some((c) => c === 'posts' || c === 'replies') ? plain.min(1, 'Pick at least one network') : plain)),
  audience: y.string().default('').when('can', ([can], plain) => ((can as string[]).includes('email') ? plain.required('Pick who its emails are for') : plain)),
  most: rules.whole(1, 10, 'Pick 1 to 10'),
  days: y.array().of(y.string().required()).default([]).when('on', ([on], plain) => (on ? plain.min(1, 'Pick the days it works') : plain)),
  hour: rules.whole(0, 23, 'Pick an hour of the day'),
  on: y.boolean().default(false),
  reviewer: rules.email(),
});
/** The words of a draft that waits for a decision; `kind` tells which of them it needs. */
export const draftSchema = y.object({
  kind: y.string().default(''),
  title: rules.text(200).required('Give it a title'),
  subject: whenIs('kind', 'email', rules.text(200).required('Write the subject')),
  text: rules.text(20_000).required('Write the text'),
  mediaUrl: media(),
  at: y.string().default(''),
});

// ---- Found contacts ----
export const findSchema = y.object({
  source: y.string().required('Pick where to look'),
  what: rules.text(120).when('source', ([source], plain) => (source === 'comments' ? plain : plain.required('Say what to look for, in a few words'))),
  area: rules.text(120),
  owner: rules.email(),
});
/** Who is looked for, for AI to judge found people by. */
export const judgeSchema = y.object({ about: rules.text(2000).required('Say who you look for and why you write') });
export const foundEditSchema = y.object({
  name: rules.text(120).required('Write a name'), email: rules.email(), phone: rules.text(40), company: rules.text(120), city: rules.text(120), website: rules.text(500), owner: rules.email(),
});
/** A line of the win-back desk's call log, and the list picked people go on. */
export const callSchema = y.object({ outcome: y.string().required(), text: rules.text(1000).when('outcome', ([o], plain) => (o === 'note' ? plain.required('Write the note') : plain)) });
export const onListSchema = y.object({ audience: y.string().required('Pick a list') });
/** What a yes, a no or a new owner carries; the action decides which of them are asked for. */
export const decideSchema = y.object({ audience: y.string().default(''), tags: fileTags(), passOn: y.boolean().default(false), note: rules.text(500), owner: rules.email() });
