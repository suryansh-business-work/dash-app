/**
 * The forms' rules: the same limits and messages the CRM server checks, so a request it would refuse is caught
 * here first.
 */
import { HEX_COLOR, mentionsOf, plainTextOf, rules, y, type FileValue, type FilterTree } from '@dashapp/platform-ui';
import type { FieldKind, Option, Shown, Stage, StagesAnswer } from './api.ts';
import { CALL_PROMPT_LIMITS, normalizeTitles } from './data/api.ts';
import type { EmailMode } from './leads/detail/api.ts';
import { choicesOf, type SurveyQuestionDef } from './leads/detail/tabsApi.ts';
import type { Evidence } from './quality/api.ts';
import { MAX_NOTE } from './research/api.ts';
import { slugify, type AiPrompt, type AssetKind, type EmailSettingsView, type Variable } from './templates/api.ts';
import { MAX_REASON } from './tools/api.ts';

const under = (what: string, max: number) => y.string().max(max, `Keep the ${what} under ${max} characters`).default('');

type Wrong = InstanceType<typeof y.ValidationError>;
/** The mistakes a check of a whole list found, each at its own field. */
export const each = (wrong: Wrong[]) => wrong.length === 0 || new y.ValidationError(wrong);

// ---- Lead stages ----

/** Stages that were saved before, are gone from `next`, and still hold leads. */
export function removedWithLeads(saved: readonly Stage[], next: readonly Stage[], counts: Record<string, number>): Stage[] {
  const kept = new Set(next.map((s) => s.key).filter(Boolean));
  return saved.filter((s) => !kept.has(s.key) && (counts[s.key] ?? 0) > 0);
}

/** The whole-list rules the server checks (`stages::validate`). */
export function listIssues(stages: readonly Stage[]): string[] {
  const out: string[] = [];
  if (stages.length < 2) out.push('A pipeline needs at least 2 stages.');
  if (stages.length > 20) out.push('A pipeline can have at most 20 stages.');
  if (!stages.some((s) => s.outcome === 'open')) out.push('At least one stage must be an open (working) stage.');
  if (stages.filter((s) => s.outcome === 'won').length !== 1) out.push('Exactly one stage must be the Won stage.');
  const lastOpen = stages.map((s) => s.outcome).lastIndexOf('open');
  const firstClosed = stages.findIndex((s) => s.outcome !== 'open');
  if (firstClosed >= 0 && firstClosed < lastOpen) out.push('Won and Lost stages must come after every open stage.');
  return out;
}

const stage = y.object({
  key: y.string().default(''),
  name: under('name', 40).trim().required('Give the stage a name'),
  description: under('description', 240),
  exitCriteria: under('exit criteria', 500),
  tone: y.string().required(),
  phase: y.string<Stage['phase']>().required(),
  outcome: y.string<Stage['outcome']>().required(),
  probability: y.number().min(0, 'Between 0 and 100').max(100, 'Between 0 and 100').nullable().default(null),
  targetDays: y.number().integer('Whole days').min(1, 'At least 1 day').max(365, 'At most 365 days').nullable().default(null),
});

const nameOf = (s: Stage) => s.name.trim().toLowerCase();

/** Every stage of `own` that `next` does not have and that holds leads needs a stage for them. */
const reassign = (own: StagesAnswer | null, next: (form: { stages: Stage[] }) => readonly Stage[]) =>
  y.mixed<Record<string, string>>().default({}).test('moves', (value, { parent, createError }) => {
    const to = next(parent);
    return each(removedWithLeads(own?.stages ?? [], to, own?.counts ?? {})
      .filter((s) => !to.some((x) => x.key === value[s.key]))
      .map((s) => createError({ path: `reassign.${s.key}`, message: `Pick where the ${own!.counts[s.key]} leads in “${s.name}” go.` })));
  });

export const stagesSchema = (saved: StagesAnswer | null) => y.object({
  stages: y.array(stage).default([])
    .test('names', (list, { createError }) => each(list.flatMap((s, i) =>
      (nameOf(s) && list.slice(0, i).some((x) => nameOf(x) === nameOf(s)) ? [createError({ path: `stages[${i}].name`, message: 'Two stages cannot share a name' })] : [])))),
  reassign: reassign(saved, (form) => form.stages),
});

export const shareSchema = (own: StagesAnswer, shared: readonly Stage[]) => y.object({ reassign: reassign(own, () => shared) });

export const MAX_GOAL = 600;
export const goalSchema = y.object({ goal: under('goal', MAX_GOAL) });

// ---- Dynamic fields ----

export const fieldSchema = y.object({
  key: y.string().default(''),
  label: under('label', 80).trim().required('Label is required').matches(/[\p{L}\p{N}]/u, { message: 'Label must contain letters or numbers.', excludeEmptyString: true }),
  kind: y.string<FieldKind>().required(),
  options: y.array(y.mixed<Option>().required()).default([])
    .test('some', 'Add at least one option for a Select field.', (options, { parent }) => parent.kind !== 'select' || parent.optionList !== '' || options.some((o) => o.label.trim())),
  optionList: y.string().default(''),
  multi: y.boolean().default(false),
  placeholder: under('placeholder', 200),
  defaultValue: y.string().default(''),
  hint: under('hint', 200),
  leadTypes: y.mixed<Shown>().required().test('some', 'Pick at least one lead type, or switch the field off.', (shown) => shown.every || shown.leadTypes.length > 0),
  required: y.boolean().default(false),
  active: y.boolean().default(true),
});

// ---- Emails and reminders ----

export const emailSettingsSchema = y.object({
  fromName: under('sender name', 80).trim(),
  replyTo: rules.email(),
  signature: under('signature', 2000),
  footer: under('footer', 1000),
});

export const reminderSchema = y.object({
  title: under('title', 200).trim().required('Title is required'),
  dueAt: y.string().required('Due date is required').test('time', 'Pick a valid due date & time.', (v) => !v || !Number.isNaN(new Date(v).getTime())),
  notes: under('notes', 2000).trim(),
  lead: y.string().default(''),
});

// ---- Audience ----

/** Text with several values in it, as a list. */
const list = (by: RegExp) => y.array(y.string().defined()).transform((_, typed) => String(typed).split(by).map((x) => x.trim()).filter(Boolean)).default([]);

export const bulkEditSchema = y.object({
  addTags: list(/,/),
  removeTags: list(/,/),
  list: y.string().default(''),
  campaign: y.string<'' | 'exclude' | 'include'>().default(''),
});

export const listSchema = y.object({
  name: y.string().trim().required('Give the list a name.'),
  description: y.string().default(''),
  kind: y.string().required(),
  filter: y.mixed<FilterTree>().required(),
});

const oneFile = () => y.array(y.mixed<FileValue>().required()).default([]);
export const sendSchema = y.object({
  name: y.string().trim().required('Give the send a name.').max(120, 'Keep the name under 120 characters.'),
  channel: y.string().required(),
  subject: y.string().trim().default('').when('channel', { is: 'email', then: (s) => s.required('Add a subject for an email send.') }),
  message: y.string().trim().required('Write a message first.'),
  audienceList: y.string().default(''),
  audienceType: y.string().required(),
  file: oneFile(),
});

const count = () => y.number().integer().min(0).default(0);
const clock = (example: string) => y.string().trim().default('').matches(/^\d{2}:\d{2}$/, `Use HH:mm, such as ${example}.`);
export const safetySchema = y.object({
  dailyCap: count(),
  hourlyCap: count(),
  minGapSeconds: count().test('gap', 'Use at most the longest gap.', (v, { parent }) => v <= parent.maxGapSeconds),
  maxGapSeconds: count(),
  quietStart: clock('21:00'),
  quietEnd: clock('09:00'),
  autoPause: y.boolean().default(false),
});

// ---- A lead's logs and evidence ----

export const SUMMARY_MAX = 200;
export const logSchema = y.object({
  summary: y.string().trim().max(SUMMARY_MAX, `At most ${SUMMARY_MAX} characters.`).default(''),
  bodyHtml: y.string().default('').test('some', 'Write something in the log before saving.', (html) => plainTextOf(html).trim() !== '' || mentionsOf(html).length > 0),
});

export const evidenceSchema = y.object({
  status: y.string<Evidence>().required(),
  evidence: y.string().trim().max(1000, 'Keep it to 1000 characters.').default('')
    .when('status', { is: 'verified', then: (s) => s.min(3, 'Say what proves it (at least 3 characters).') })
    .when('status', { is: 'failed', then: (s) => s.min(3, 'Say why it is not met (at least 3 characters).') }),
  source: y.string().trim().max(500, 'Keep the link under 500 characters.')
    .matches(/^https?:\/\/\S+\.\S+$/i, { message: 'Enter a full http(s) link, e.g. https://instagram.com/name.', excludeEmptyString: true }).default(''),
  notes: y.string().trim().max(1000, 'Keep the notes to 1000 characters.').default(''),
});

// ---- Research ----

const brief = (max: number) => y.string().trim().max(max, `Keep this under ${max} characters`).default('');
const score = 'Enter a score from 0 to 100, with at most 2 decimals';
export const discoverySchema = y.object({
  leadType: y.string().default(''),
  city: y.string().trim().required('Pick the city to search').min(2, 'Keep the city between 2 and 80 characters').max(80, 'Keep the city between 2 and 80 characters'),
  area: brief(80),
  category: brief(80),
  keywords: brief(200),
  targetCount: rules.whole(1, 100, 'Enter a whole number from 1 to 100'),
  minScore: y.number().typeError(score).min(0, score).max(100, score).test('decimals', score, (n) => n == null || Math.round(n * 100) === n * 100).nullable().default(null),
  sources: y.array(y.string().defined()).default([]),
  aiEvidence: y.boolean().default(true),
});

const plain = () => y.string().trim().default('');
export const candidateSchema = y.object({
  name: plain().min(2, 'Enter a name of at least 2 characters.'),
  leadType: plain(),
  city: plain(),
  area: plain(),
  category: plain(),
  phones: list(/[,;\n]/),
  emails: list(/[,;\n]/),
  website: plain(),
  socialProfile: plain(),
  sourceUrl: plain(),
  description: plain(),
});

export const decisionSchema = y.object({ allow: y.boolean().default(false), note: y.string().trim().max(MAX_NOTE, `Keep the reason under ${MAX_NOTE} characters.`).default('') });

// ---- Email templates ----

export const newTemplateSchema = y.object({
  name: plain().required('Name is required.'),
  slug: plain().test('slug', 'Use lowercase letters, digits and dashes, e.g. welcome-email.', (slug) => slugify(slug) === slug)
    .test('derived', 'Slug is required.', (slug, { parent }) => slug !== '' || !parent.name || slugify(parent.name) !== ''),
  subject: plain().required('Subject is required.'),
  description: plain(),
  prompt: plain(),
});

export const templateSchema = y.object({
  name: plain().required('Name is required.'),
  audience: y.string().required(),
  subject: plain().required('Subject is required.'),
  description: plain(),
  active: y.boolean().default(false),
  mjml: y.string().default('').test('some', 'The MJML is empty.', (mjml) => mjml.trim() !== ''),
  variables: y.array(y.mixed<Variable>().required()).default([]),
});

export const testSchema = y.object({
  to: rules.email().required('Enter a valid email address'),
  vars: y.array(y.object({ sample: y.string().default('') })).default([]),
});

/** Every colour, font and size of the theme. */
export const themeSchema = ({ theme, ranges }: Pick<EmailSettingsView, 'theme' | 'ranges'>) => y.object({
  ...Object.fromEntries(Object.keys(theme).filter((key) => key.endsWith('Color')).map((key) => [key, y.string().default('').matches(HEX_COLOR, 'Enter a hex colour like #D10F49')])),
  ...Object.fromEntries(ranges.map((r) => [r.key, rules.whole(r.min, r.max, `Use a whole number from ${r.min} to ${r.max}`)])),
  headingFont: y.string().required(),
  bodyFont: y.string().required(),
  colorMode: y.string().required(),
});

export const promptSchema = ({ required, maxLength }: Pick<AiPrompt, 'required' | 'maxLength'>) => y.object({
  content: y.string().default('')
    .test('some', 'The prompt cannot be empty', (text) => text.trim() !== '')
    .max(maxLength, `Keep the prompt under ${maxLength} characters`)
    .test('placeholders', (text, { createError }) => {
      const missing = text.trim() ? required.filter((name) => !new RegExp(`\\{\\{\\s*${name.replace(/[.]/g, '\\.')}\\s*\\}\\}`).test(text)) : [];
      return missing.length === 0 || createError({ message: `Keep ${missing.map((m) => `{{${m}}}`).join(', ')} in the prompt; the CRM fills them in.` });
    }),
});

export const imageLinkSchema = y.object({
  kind: y.string<AssetKind>().required(),
  url: plain().required('Enter the link of the image').matches(/^https:\/\/\S+$/i, { message: 'Images must be files served over https.', excludeEmptyString: true }),
  name: plain(),
});
export const imageNameSchema = y.object({ name: plain().required('Enter a name.') });
export const inboxesSchema = y.object({ leadInboxes: y.array(rules.email()).default([]) });

// ---- Tools ----

export const checkSchema = y.object({ email: rules.email().required('Enter an email address') });
export const moveSchema = y.object({
  from: y.string().default(''),
  to: y.string().default('').required('Pick a lead type to move to').notOneOf([y.ref('from')], 'Pick a different type'),
  reason: plain().max(MAX_REASON, `Keep the reason under ${MAX_REASON} characters`),
});
export const replaceSchema = y.object({
  field: y.string().default('').required('Pick what to change.'),
  from: y.string().default('').required('Pick the value to change.'),
  to: y.string().default('').required('Pick the value they get.'),
});

/** One entry per line: trimmed, without the empty ones. */
const lines = () => y.array(y.string().defined()).default([])
  .transform((_, typed: string) => typed.split('\n').map((line) => line.trim()).filter(Boolean));

// ---- One lead ----

export const stageSchema = y.object({ stage: y.string().default('').required('Pick the new stage'), reason: y.string().default('') });

/** A search around the browser, or around one of `cities`. */
export const placeLeadsSchema = y.object({
  leadType: y.string().default(''),
  city: y.string().trim().required('Say the city').max(80, 'Keep the city under 80 characters'),
  category: y.string().trim().required('Say the category').max(80, 'Keep the category under 80 characters'),
});
export const nearSchema = (cities: readonly string[]) => y.object({
  source: y.string<'me' | 'place'>().required(),
  city: y.string().default('').test('city', 'Pick a city', (city, { parent }) => parent.source === 'me' || cities.includes(city)),
  area: y.string().default(''),
  radiusKm: y.number().required(),
});

export const leadPhone = () => y.string().trim().default('').test('phone', 'Enter a valid number', (v) => !v || (/^[0-9+\-\s()]{0,20}$/.test(v) && v.replace(/\D/g, '').length >= 7));
export const callSchema = y.object({
  talkFrom: y.string<'PHONE' | 'BROWSER'>().required(),
  connection: y.string().default(''),
  to: leadPhone().required('Enter a valid number'),
  agentPhone: leadPhone().test('some', 'Add the phone that should ring for you.', (v, { parent }) => parent.talkFrom === 'BROWSER' || Boolean(v)),
});

/** Addresses separated by commas. */
const copies = () => y.string().default('').test('emails', 'Enter email addresses separated by commas', (v) => v.split(/[,;\s]+/).every((one) => !one || /^[^@]+@[^@.]+(\.[^@.]+)+$/.test(one)));
const mailFiles = () => y.array(y.mixed<FileValue>().required()).default([]).max(10, 'An email takes at most 10 files');
export const answerSchema = y.object({ cc: copies(), text: plain().required('Write the message'), files: mailFiles() });

export const coldEmailsSchema = y.object({
  offer: plain().required('Say what you offer').max(2000, 'Use at most 2,000 characters'),
  brief: plain().required('Say what the email should do').max(2000, 'Use at most 2,000 characters'),
  tones: y.array(y.string().required()).default([]).min(1, 'Pick at least one tone').max(4, 'Pick at most 4 tones'),
});
export const composeSchema = y.object({
  provider: y.string().default('default'),
  to: rules.email().required('Enter a valid email address'),
  mode: y.string<EmailMode>().required(),
  cc: copies(),
  files: mailFiles(),
  subject: plain().test('some', 'Add a subject', (v, { parent }) => parent.mode === 'template' || v !== ''),
  template: y.string().default('').test('some', 'Pick a saved template.', (v, { parent }) => parent.mode !== 'template' || v !== ''),
  values: y.mixed<Record<string, string>>().default({}),
  text: y.string().default('').test('some', 'Write the message', (v, { parent }) => parent.mode !== 'text' || v.trim() !== ''),
  rich: y.string().default('').test('some', 'Write the message', (v, { parent }) => parent.mode !== 'rich' || plainTextOf(v) !== ''),
});

/** A WhatsApp message to a lead: free text, or an approved template with its values (one per line). */
export const whatsappSchema = y.object({
  to: plain().required('Pick a number.'),
  mode: y.string().oneOf(['text', 'template']).required(),
  text: plain().max(1000, 'Keep the message under 1000 characters.').when('mode', ([mode], s) => (mode === 'text' ? s.required('Write the message.') : s)),
  template: plain().when('mode', ([mode], s) => (mode === 'template' ? s.required('Pick a template.') : s)),
  variables: y.string().max(6000, 'Use shorter values.').default(''),
  mediaUrl: rules.url(),
  file: oneFile(),
});
export const smsSchema = y.object({ to: y.string().required(), text: plain().required('Write the message').max(480, 'Keep the message under 480 characters.') });

export const transcriptSchema = y.object({ transcript: plain().required('The transcript is empty.') });
export const recordingSchema = y.object({ url: plain().required('Enter the link of the recording.').matches(/^https:\/\/\S+$/i, { message: 'Enter a full link starting with https://', excludeEmptyString: true }) });
export const pagesSchema = ({ min, max }: { min: number; max: number }) => y.object({ limit: rules.whole(min, max, `Enter a number from ${min} to ${max}.`) });

// ---- Lead settings ----

const coordinate = (what: string, max: number) => {
  const say = `Enter a ${what} from -${max} to ${max}`;
  return y.number().typeError(say).required(say).min(-max, say).max(max, say);
};
const point = { lat: coordinate('latitude', 90), lng: coordinate('longitude', 180) };
/** The names of a list, each once, whatever their capitals. */
const once = (message: string) => function check(rows: Array<{ name: string }>, { path, createError }: { path: string; createError: (error: { path: string; message: string }) => Wrong }) {
  const names = rows.map((row) => row.name.toLowerCase());
  return each(names.flatMap((name, i) => (name && names.indexOf(name) < i ? [createError({ path: `${path}[${i}].name`, message })] : [])));
};
export const locationsSchema = y.object({
  cities: y.array(y.object({
    name: plain().required('City name is required'),
    ...point,
    areas: y.array(y.object({ name: plain().required('Area name is required'), ...point })).default([]).test('once', once('This area is already in the city')),
  })).default([]).test('once', once('This city is already on the list')),
});

const bound = () => y.number().transform((v: number, given: unknown) => (given === '' || given === null || given === undefined ? null : v)).typeError('Enter a number.').nullable().default(null);
export const surveySchema = y.object({
  title: plain().required('Give the survey a title.'),
  description: y.string().default(''),
  category: y.string().default(''),
  subCategory: y.string().default(''),
  active: y.boolean().default(true),
  cover: y.string().trim().default('').matches(/^https:\/\/\S+$/, { message: 'Give an address that starts with https://', excludeEmptyString: true }),
  progress: y.boolean().default(true),
  thanksTitle: under('title', 200).trim(),
  thanksButton: under('button', 60).trim(),
  thanksLink: y.string().trim().default('').matches(/^https:\/\/\S+$/, { message: 'Give an address that starts with https://', excludeEmptyString: true })
    .test('both', 'Give the button its words and its link, or neither.', (link, { parent }) => !link === !parent.thanksButton),
  questions: y.array(y.object({
    qid: y.string().default(''),
    type: y.string<SurveyQuestionDef['type']>().required(),
    label: plain().required('Give it a label.'),
    help: y.string().default(''),
    required: y.boolean().default(false),
    multi: y.boolean().default(false),
    options: lines().test('two', 'A choice needs at least two options.', (options, { parent }) => !['MCQ', 'DROPDOWN'].includes(parent.type) || choicesOf(options).options.length >= 2),
    placeholder: under('example', 200).trim(),
    min: bound(),
    max: bound().test('order', 'The largest is below the smallest.', (max, { parent }) => parent.type !== 'NUMBER' || max === null || parent.min === null || max >= parent.min)
      .test('scale', 'Pick 3 to 10.', (max, { parent }) => parent.type !== 'RATING' || max === null || (max >= 3 && max <= 10)),
  })).default([]).test('some', 'Add at least one question.', (list) => list.some((q) => q.type !== 'SECTION')),
});

export const surveyShareSchema = y.object({
  mode: y.string().oneOf(['anonymous', 'verified'], 'Pick how people answer.').default('anonymous'),
  thanks: under('thank-you text', 1000).trim(),
  closesOn: y.string().default(''),
  maxAnswers: bound().test('count', 'Enter 1 or more.', (n) => n === null || (Number.isInteger(n) && n >= 1)),
});
export const surveyEmailSchema = y.object({
  email: y.string().trim().required('Enter your email address.').email('Enter an email address like name@example.com.').default(''),
});
export const surveyCodeSchema = y.object({
  code: y.string().transform((v: string) => v.replace(/\D/g, '')).length(6, 'Enter the six digits from the email.').default(''),
});

// ---- Data ----

const { nameMin, nameMax, descriptionMax, contextMin, contextMax } = CALL_PROMPT_LIMITS;
export const callPromptSchema = y.object({
  name: plain().min(nameMin, `Name must be at least ${nameMin} characters`).max(nameMax, `Keep the name under ${nameMax} characters`),
  description: under('description', descriptionMax).trim(),
  language: y.string().default('').required('Select a language'),
  audience: y.string().default(''),
  script: plain().min(contextMin, `Add at least ${contextMin} characters of context`).max(contextMax, `Context is too long (max ${contextMax} characters)`),
  active: y.boolean().default(true),
});

const appliesTo = y.array(y.string().defined()).default([]).min(1, 'Turn on at least one lead type.');
export const servicesSchema = y.object({
  group: plain().required('Group is required'),
  subGroup: plain(),
  titles: y.array(y.string().defined()).default([]).transform(normalizeTitles).min(1, 'Add at least one service title'),
  appliesTo,
});
export const serviceSchema = y.object({ title: plain().required('Title is required'), active: y.boolean().default(true), appliesTo });

export const optionListSchema = y.object({ name: plain().required('Name is required'), key: plain(), itemName: plain(), description: plain(), starter: lines() });
const order = 'Use a whole number from 0 up.';
export const optionSchema = y.object({
  name: plain().required('Name is required.'),
  sortOrder: y.number().typeError(order).integer(order).min(0, order).default(0),
  active: y.boolean().default(true),
});
export const insteadSchema = y.object({ to: y.string().default('').required('Pick what they get instead.') });

// ---- The scoring model ----

/** Only that the numbers are numbers: the server checks the rest as one types. */
const amount = (what: string) => y.number().typeError(`${what} must be a number.`).required(`${what} must be a number.`);
const check = {
  key: y.string().default(''),
  name: y.string().default(''),
  mandatory: y.boolean().default(false),
  autoCheck: y.string().default('none'),
  threshold: y.number().nullable().default(null),
  guidance: y.string().default(''),
};
export const modelSchema = y.object({
  criteria: y.array(y.object({
    ...check,
    weightage: amount('Weightage'),
    enabled: y.boolean().default(true),
    subCriteria: y.array(y.object({ ...check, points: amount('Points') })).default([]),
  })).default([]),
  /** Null: the gates alone decide. */
  minQualificationScore: y.number().nullable().defined('The minimum qualifying score must be a number.'),
  bands: y.array(y.object({ key: y.string().default(''), label: y.string().default(''), min: amount('The band start'), tone: y.string().default('warning') })).default([]),
  changeNote: plain(),
});

const often = 'Repeat every 7, 14, 30 or 90 days';
const everyDays = y.number().typeError(often).required(often).oneOf([7, 14, 30, 90], often);
export const repeatSchema = discoverySchema.concat(y.object({ everyDays }));
export const repeatChangeSchema = y.object({ everyDays });
