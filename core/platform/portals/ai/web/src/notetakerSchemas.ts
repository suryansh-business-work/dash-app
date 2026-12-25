/** The forms of the Note Taker, checked the way the server checks them. */
import { rules, y } from '@dashapp/platform-ui';
import { NOTE_LISTS } from './notetakerApi.ts';

const MEET = /^https:\/\/meet\.google\.com\/[a-z]{3}-[a-z]{4}-[a-z]{3}(?:[?#].*)?$/;
export const MAX_WORDS = 200_000;
const ROWS = 60;
const MAX_SHARED = 20;
const POINT = 600;

/** A text typed one point to a line. */
const lines = (what: string) => y.array(y.string().defined()).defined()
  .transform((_, typed: string) => typed.split('\n').map((s) => s.trim()).filter(Boolean))
  .max(ROWS, `Use ${ROWS} ${what} at most.`)
  .test('long', `Keep each point to ${POINT} characters.`, (all) => all.every((s) => s.length <= POINT));

const EMAIL = /^[^@\s]+@[^@\s]+\.[^@\s]+$/;
/** Email addresses typed one to a line or separated by commas. */
const people = (most: number, tooMany: string) => y.array(y.string().defined()).defined()
  .transform((_, typed: string) => typed.split(/[\s,]+/).map((s) => s.trim()).filter(Boolean))
  .max(most, tooMany)
  .test('emails', 'Enter email addresses separated by commas or lines.', (all) => all.every((e) => EMAIL.test(e)));

/** A meeting to book, or the words of one that is over. */
export const meetingSchema = y.object({
  how: y.string<'meet' | 'words'>().defined(),
  title: rules.text(200).required('Name the meeting.'),
  meetUrl: y.string().trim().default('').when('how', ([how], s) => (how === 'meet'
    ? s.required('Paste the Google Meet link.').matches(MEET, 'Use a Google Meet link, like https://meet.google.com/abc-defg-hij.')
    : s)),
  when: y.string<'now' | 'later'>().defined(),
  startsAt: y.string().default('').when(['how', 'when'], ([how, when], s) => (how === 'meet' && when === 'later' ? s.required('Choose the date and time.') : s)),
  language: y.string().defined(),
  use: y.string().defined(),
  guests: people(50, 'Name 50 people at most.'),
  consent: y.boolean().defined().when('how', ([how], s) => (how === 'meet' ? s.oneOf([true], 'Confirm that everyone in the meeting has been told it is recorded.') : s)),
  text: y.string().default('').when('how', ([how], s) => (how === 'words'
    ? s.trim().required('Paste the words of the meeting, or choose a file.').max(MAX_WORDS, `Use ${MAX_WORDS} characters at most.`)
    : s)),
  fileName: y.string().defined(),
});

/** The words of a meeting that has none yet. */
export const wordsSchema = y.object({
  text: y.string().trim().required('Paste the words of the meeting, or choose a file.').max(MAX_WORDS, `Use ${MAX_WORDS} characters at most.`),
  fileName: y.string().defined(),
});

const item = y.object({
  text: y.string().trim().required('Say what needs doing.').max(POINT, `Keep it to ${POINT} characters.`),
  owner: rules.text(120),
  due: rules.text(120),
  done: y.boolean().defined(),
});

/** The notes of a meeting, as a person edits them: every list is one point to a line. */
export const notesSchema = y.object({
  summary: rules.text(4000),
  actionItems: y.array(item).defined().max(ROWS, `Use ${ROWS} action items at most.`),
  ...Object.fromEntries(NOTE_LISTS.map(([key, label]) => [key, lines(label.toLowerCase())])) as Record<(typeof NOTE_LISTS)[number][0], ReturnType<typeof lines>>,
});

/** The colleagues a meeting is shared with, one address to a line. */
export const sharingSchema = y.object({ emails: people(MAX_SHARED, `Share with ${MAX_SHARED} people at most.`) });

/** A speaker's new name. */
export const speakerSchema = y.object({ to: rules.text(60).required('Give the speaker a name.') });

const whole = (min: number, max: number, unit: string) => rules.whole(min, max, `Enter a whole number of ${unit} from ${min} to ${max}.`);

/** How the note taker works for the organization. */
export const notetakerSettingsSchema = y.object({
  enabled: y.boolean().defined(),
  botName: rules.text(60).required('Give the note taker a name.'),
  defaultLanguage: y.string().defined(),
  consentMessage: rules.text(500),
  maxMinutes: whole(5, 240, 'minutes'),
  segmentSeconds: whole(60, 900, 'seconds'),
  aloneMinutes: whole(1, 60, 'minutes'),
  maxQueue: whole(1, 200, 'meetings'),
  audioRetentionHours: whole(0, 720, 'hours'),
  transcriptRetentionDays: whole(0, 3650, 'days'),
  allowSharing: y.boolean().defined(),
  calendarJoin: y.boolean().defined(),
  viewerEmails: people(50, 'Name 50 people at most.'),
});
