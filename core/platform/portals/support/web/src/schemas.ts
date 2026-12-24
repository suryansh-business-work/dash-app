/**
 * The forms' rules: the same limits and messages the Support server checks, so a request it would refuse is caught
 * here first.
 */
import { dates, plainTextOf, rules, y, type FileValue } from '@dashapp/platform-ui';
import type { VisitorFile } from './files.tsx';

const CHOOSE = 'Choose one of the options';
const { text, email } = rules;
const flag = y.boolean().default(false);
/** The box only robots fill (`Trap`). */
const website = y.string();
const files = y.array(y.mixed<FileValue>().defined()).default([]);
/** Files someone without sign-in adds: the keys of the ones that arrived. */
const sentFiles = y.array(y.mixed<VisitorFile>().defined()).default([]);
const allSent = sentFiles.test('sent', 'Wait until every file is sent', (list) => list.every((f) => f.key));

const LONGEST = 10000;
/** Formatted text (HTML) that has words in it, measured as the reader sees it. */
const said = (html: unknown) => plainTextOf(String(html)).trim();
const rich = () => y.string().defined().test('long', `Use at most ${LONGEST} characters`, (html) => said(html).length <= LONGEST);

export const ticketSchema = y.object({
  subject: text(200).required('Subject is required'),
  customer: text(200),
  email: email(),
  phone: text(40),
  channel: text(),
  category: text().required(CHOOSE),
  priority: text().required(CHOOSE),
  description: rich().test('something', 'Message is required', (html) => Boolean(said(html))),
  assignee: email(),
  attachments: files,
});

/** One change for many tickets; what stays empty is left as it is. */
export const changeSchema = y.object({ status: text(), priority: text(), assignee: text() });

/** A formatted reply to a ticket: words, files or both. */
export const richReplySchema = y.object({
  body: rich().test('something', 'Reply text is required', (html, { parent }) => Boolean(said(html) || parent.attachments.length)),
  attachments: files,
});

/** What a visitor writes in a chat: words, files or both. */
export const visitorReplySchema = y.object({
  body: text(2000).test('something', 'Write a message or add a file', (body, { parent }) => Boolean(body || parent.files.length)),
  files: allSent,
});

/** A message: text, files or both. */
export const replySchema = (nothing = 'Reply text is required') => y.object({
  body: text(10000).test('something', nothing, (body, { parent }) => Boolean(body || parent.attachments?.length)),
  attachments: files,
});

export const reasonSchema = y.object({ reason: text(500) });
export const whySchema = y.object({ reason: text(500).required('Say why') });
export const paymentSchema = y.object({ reference: text(120) });

/** 1 to 5 and a comment. */
export const feedbackSchema = (unrated: string) => y.object({ rating: rules.whole(1, 5, unrated), comment: text(1000) });

/** A comment a visitor writes under a learning video. */
export const commentSchema = y.object({ name: text(60), text: text(500).required('Write a comment') });

/** Who a chat's visitor is. */
export const visitorSchema = y.object({ visitor: text(120).required("Enter the visitor's name"), email: email(), phone: text(40) });

/** A chat a visitor starts: only the message is needed. */
export const startChatSchema = y.object({ visitor: text(120), email: email(), message: text(2000).required('Write a message'), website });

/** The address a customer's list of tickets goes to. */
export const myTicketsSchema = y.object({ email: email().required('Enter your email'), website });

/** Where a transcript goes. */
export const transcriptSchema = y.object({ to: email().required('Enter a valid email address') });

/** A new ticket from a customer's own page. */
export const customerTicketSchema = y.object({ subject: text(200).required('Subject is required'), description: text(10000).required('Message is required') });

const digits = (v: string) => v.replace(/\D/g, '').length;
/** An urgent alert: a way to reach the person, and little else. */
const urgent = {
  name: text(120),
  phone: text()
    .test('phone', 'Enter a valid phone number', (v) => !v || digits(v) >= 6)
    .test('reach', 'Enter a phone number, so we can reach you', (v, { parent }) => Boolean(v || parent.email)),
  email: email(),
  message: text(1000),
  place: text(300),
};
/** Sent from the help page. An alert never waits for a picture: the ones that arrived go with it. */
export const urgentSchema = y.object({ ...urgent, files: sentFiles, website });
/** Logged by an agent. */
export const loggedAlertSchema = y.object({ ...urgent, photos: files.max(5, 'Add at most 5 pictures') });

export const resolutionSchema = y.object({ resolution: text(2000).required('Write how it ended') });

/** A question from the public help page. */
export const questionSchema = y.object({ question: text(500).required('Question is required').min(5), email: email(), website });

export const callbackSchema = y.object({
  name: text(200).required("Enter the customer's name"),
  phone: text(40).required('No phone number to call'),
  email: email(),
  reason: text(500),
  preferredTime: text(),
  website,
});

const MINUTES = 'Enter the minutes, more than 0';
/** The call outcome: minutes may be blank; a number must be more than 0. */
export const outcomeSchema = y.object({
  durationMinutes: y.number().typeError(MINUTES).moreThan(0, MINUTES).nullable().default(null),
  conclusion: text(1000),
});

export const faqSchema = y.object({
  question: text(500).required('Question is required'),
  answer: text(10000).required('Answer is required'),
  category: text().required(CHOOSE),
  active: flag,
});

/** The Report a Problem form, with the minimum length the Settings page sets. */
export const problemSchema = (minLength: number) => y.object({
  reporter: text(200).required('Say who reported it'),
  email: email(),
  category: text().required('Pick a category'),
  message: text(5000).min(minLength, `Please write at least ${minLength} characters`),
  platform: y.string(),
  website,
});
/** A form of the help page that also asks a small sum. */
export const withSum = (schema: ReturnType<typeof y.object>) => schema.shape({ sumAnswer: text(10).required('Answer the sum') });
/** The same on the help page, with screenshots. */
export const visitorProblemSchema = (minLength: number) => problemSchema(minLength).shape({ files: allSent });

/** A yes an agent needs about a ticket. */
export const approvalSchema = y.object({
  kind: text().required(CHOOSE),
  what: text(160).required('Say what should be allowed'),
  why: text(2000).required('Say why'),
});

export const playbookSchema = y.object({
  question: text(200).required('Write what customers ask'),
  answer: text(8000).required('Write what we say'),
  category: text().required(CHOOSE),
  tags: y.array(y.string().defined()).default([]),
  active: flag,
});
export const cannedSchema = y.object({
  title: text(120).required('Give the reply a name'),
  category: text(),
  body: text(5000).required('Write the reply'),
  active: flag,
});
export const askPlaybookSchema = y.object({ question: text(500).required('Enter a question') });

export const ruleSchema = y.object({
  name: text(200).required('Name this rule'),
  event: text().required('Choose when it alerts'),
  channel: text(),
  destination: text().required('Say where it goes'),
  message: text(2000),
  active: flag,
});

export const VIDEO_FORMATS = ['mp4', 'mov', 'webm', 'm4v'] as const;
export const MAX_LEARNING_SECONDS = 900;

const HTTPS = /^https:\/\/[^\s]+$/i;
const seconds = () => rules.whole(0, MAX_LEARNING_SECONDS, `Use a whole number of seconds from 0 to ${MAX_LEARNING_SECONDS}`).default(0);
/** At most this many other languages for one learning. */
export const MOST_VERSIONS = 5;
/** The same recording in another language: a link to a video or a sound file, or a video sent for it. */
const versionSchema = y.object({
  language: text().required('Pick a language'),
  file: y.string().default(''),
  url: text(2000).when('file', {
    is: (file: string) => !file,
    then: (s) => s.required('Add the link or send a video').matches(HTTPS, 'The link must be an https link'),
  }),
  durationSec: seconds(),
});

/** At most this many chapters for one learning. */
export const MOST_CHAPTERS = 40;
const CHAPTER_TIME = 'Write it like 1:05';
/** A chapter as the form has it: when it starts (`1:05`) and what it is about. */
const chapterSchema = y.object({
  time: text().required(CHAPTER_TIME).test('clock', CHAPTER_TIME, (time) => msOf(time) !== null && msOf(time)! % 1000 === 0),
  title: text(80).required('Name the chapter'),
});
export const AUDIENCES = ['everyone', 'staff', 'customers', 'chosen'] as const;

/** A learning's fixed checks; the Settings rules (length window, formats, required parts) are the server's to apply. */
export const learningSchema = y.object({
  title: text(120).required('Give the learning a title'),
  description: text(2000),
  topic: text().required('Pick a topic'),
  language: text(),
  videoFile: y.string().default(''),
  videoUrl: text(2000).when('videoFile', {
    is: (file: string) => !file,
    then: (s) => s.required('Add the video link or send a video').matches(HTTPS, 'The video must be an https link'),
  }),
  durationSec: seconds(),
  audioVersions: y.array(versionSchema).max(MOST_VERSIONS, `Add at most ${MOST_VERSIONS} other languages`).default([])
    .test('languages', 'Pick a language other than the video\'s', function check(list) {
      const main = (this.parent as { language?: string }).language;
      const wrong = list.findIndex((v) => v.language === main);
      return wrong < 0 || this.createError({ path: `audioVersions.${wrong}.language`, message: 'Pick a language other than the video\'s' });
    }),
  status: y.string().oneOf(['draft', 'published']).default('draft'),
  sortOrder: rules.whole(0, 9999, 'Use a whole number from 0 to 9999').default(0),
  thumbnail: files,
  audience: y.string().oneOf(AUDIENCES).default('everyone')
    .test('chosen', 'Choose at least one person or role', (audience, { parent }) => audience !== 'chosen' || parent.audienceEmails.length > 0 || parent.audienceRoles.length > 0),
  audienceEmails: y.array(email().required('Use email addresses')).default([]),
  audienceRoles: y.array(y.string().defined()).default([]),
  area: text(),
  playlist: text(),
  chapters: y.array(chapterSchema).max(MOST_CHAPTERS, `Add at most ${MOST_CHAPTERS} chapters`).default([])
    .test('apart', 'Another chapter starts at this time', function apart(list) {
      const seen = new Set<number>();
      const again = list.findIndex((c) => {
        const at = msOf(c.time);
        if (at === null) return false;
        const twice = seen.has(at);
        seen.add(at);
        return twice;
      });
      return again < 0 || this.createError({ path: `chapters.${again}.time`, message: 'Another chapter starts at this time' });
    }),
});

/** A playlist's form. */
export const playlistSchema = y.object({
  title: text(80).required('Give the playlist a name'),
  description: text(300),
  area: text(),
  sortOrder: rules.whole(0, 9999, 'Use a whole number from 0 to 9999').default(0),
  active: y.boolean().default(true),
});

export const MOST_SUBTITLE_BYTES = 200_000;
const CLOCK = /^(?:(\d{1,2}):)?([0-5]?\d):([0-5]\d)(?:[.,](\d{1,3}))?$/;
/** "1:05.5" as milliseconds; null for anything else. */
export function msOf(clock: string): number | null {
  const m = CLOCK.exec(clock.trim());
  return m && ((Number(m[1] ?? 0) * 60 + Number(m[2])) * 60 + Number(m[3])) * 1000 + Number((m[4] ?? '').padEnd(3, '0'));
}
export function clockOf(ms: number): string {
  const s = Math.floor(ms / 1000);
  const two = (n: number) => String(n).padStart(2, '0');
  const part = String(ms % 1000).padStart(3, '0').replace(/0+$/, '');
  const hours = Math.floor(s / 3600);
  return `${hours ? `${hours}:${two(Math.floor(s / 60) % 60)}` : Math.floor(s / 60)}:${two(s % 60)}${part && `.${part}`}`;
}
const CLOCK_HINT = 'Write it like 1:05.5';
const clock = () => text().required(CLOCK_HINT).matches(CLOCK, CLOCK_HINT);
const language = () => text().required('Choose a language');
export const subtitleFileSchema = y.object({ language: language(), file: text().required('Choose a .vtt or .srt file') });
export const subtitleLinesSchema = y.object({
  language: language(),
  cues: y.array(y.object({
    start: clock(),
    end: clock().test('after', 'It ends before it starts', (end, { parent }) => !(msOf(end)! <= msOf(parent.start)!)),
    text: text(500).required('Write what is said'),
  })).default([]),
});
export const translateSchema = y.object({ to: language() });

export const mailboxSchema = y.object({ mailbox: email().required('Enter a valid email address'), displayName: rules.textOrNull() });

export const TICKET_TOKEN = '{{ticket_no}}';
const hours = () => rules.whole(1, 720, 'Use a whole number of hours from 1 to 720');

/** What a mailbox does with a new email. */
export const mailRuleSchema = y.object({
  active: flag,
  fromInbox: flag,
  ticketType: text(),
  replyTemplate: text(5000).required('Write the reply')
    .matches(/\{\{ticket_no\}\}/, 'The reply message must include {{ticket_no}} — it is the reference the sender quotes back.'),
  aiEnabled: flag,
  slaMinHours: hours(),
  slaMaxHours: hours().test('order', 'The longest time cannot be shorter than the shortest', (max, { parent }) => !(max < parent.slaMinHours)),
});

/** Rules that sort the ticket of an email by its words, typed in one box with commas between them. */
export const wordRulesSchema = y.object({
  rules: y.array(y.object({
    words: y.array(y.string().defined().max(60, 'Use at most 60 characters for a word'))
      .transform((_, typed) => String(typed).split(',').map((w) => w.trim()).filter(Boolean))
      .min(1, 'Add a word to look for').max(30, 'Use at most 30 words').default([]),
    category: text().test('does', 'Choose a category, a priority or a colleague', (v, { parent }) => Boolean(v || parent.priority || parent.assignee)),
    priority: text(),
    assignee: text(),
  })).max(20, 'Use at most 20 rules').default([]),
});

const day = () => rules.day().required('Pick the first and last day');
/** The days the insights cover. */
export const windowSchema = y.object({
  from: day(),
  to: day()
    .test('order', 'The window ends before it starts.', (to, { parent }) => to >= parent.from)
    .test('length', 'Pick at most 366 days.', (to, { parent }) => dates.calendarDays(parent.from, to) <= 366),
});

const SLA = 'Use more than 0 and at most 720 hours';
function slaHours(most = 720) {
  const wrong = SLA.replace('720', String(most));
  return y.number().typeError(wrong).required(wrong).moreThan(0, wrong).max(most, wrong);
}
const whole = (min: number, max: number) => rules.whole(min, max, `Use a whole number from ${min} to ${max}`);

/** 0 for never, or a whole number from `min` to `max`. */
const orNever = (min: number, max: number) => {
  const wrong = `Use 0 for never, or a whole number from ${min} to ${max}`;
  return rules.whole(0, max, wrong).test('never', wrong, (n) => !n || n >= min);
};

export const settingsSchema = y.object({
  slaUrgentHours: slaHours(),
  slaHighHours: slaHours(),
  slaMediumHours: slaHours(),
  slaLowHours: slaHours(),
  resolveUrgentHours: slaHours(2160),
  resolveHighHours: slaHours(2160),
  resolveMediumHours: slaHours(2160),
  resolveLowHours: slaHours(2160),
  slaOff: y.array(y.string().defined()).default([]),
  slaWarnings: flag,
  slaEscalate: flag,
  reopenDays: whole(0, 30),
  utcOffsetMinutes: whole(-720, 840),
  customerWhatsapp: flag,
  publicHelp: flag,
  callbackAiCheck: flag,
  helpExtras: y.array(y.string().defined()).default([]),
  chatWelcome: text(300),
  chatAi: flag,
  chatAgents: y.array(y.string().defined()).default([]),
  chatAiAfter: orNever(30, 3600),
  chatIdleMinutes: orNever(5, 1440),
  chatTranscript: flag,
  chatHoursOn: flag,
  chatZone: text().required('Choose a time zone from the list'),
  chatDays: y.array(y.object({ open: flag, from: text(), to: text() }))
    .test('times', 'Give every day a start and an end', (days) => days!.every((day) => day.from && day.to)).default([]),
  chatOffline: text(500),
  problemCategories: y.array(y.object({ key: y.string(), label: text(), active: flag }))
    .transform((rows: Array<{ label: string }>) => rows.filter((row) => row.label))
    .min(1, 'Keep at least one category').default([]),
  problemQuestion: text(500),
  problemHint: text(500),
  problemMinLength: whole(1, 5000),
  problemScreenshots: flag,
  problemMaxScreenshots: whole(1, 10),
  learningMaxVideoMb: whole(1, 300),
  learningFormats: y.array(y.string().defined()).min(1, 'Allow at least one video format').default([]),
  learningMinSeconds: whole(0, MAX_LEARNING_SECONDS)
    .test('order', 'The shortest length cannot be more than the longest', (min, { parent }) => !(min > parent.learningMaxSeconds)),
  learningMaxSeconds: whole(1, MAX_LEARNING_SECONDS),
  learningThumbnail: flag,
  learningDescription: flag,
  learningVertical: flag,
  learningComments: flag,
  learningShare: flag,
  learningDownload: flag,
  learningSave: flag,
  learningRating: flag,
  learningInsights: flag,
});
