import * as y from 'yup';
import type { Attendance, Claim, Days, DayDetail, Earnings, KeptPlace, Messages, PastNotice } from './api.ts';
import { PRESENCES } from './api.ts';
import type { PermissionKind, Prefs, Snapshot, ThemeChoice } from './state.ts';
import { t } from './texts.ts';

// Everything a window may ask of the main process. The main process checks each message against its schema (strict: no
// conversions, no field it does not know) before anything happens, so a window that was taken over can do no more than this.

export const LINK = /^[a-z0-9-]{3,40}$/;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const DAY = /^\d{4}-\d{2}-\d{2}$/;
/** A time of day, `14:30`. */
export const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

const object = <S extends y.ObjectShape>(shape: S) => y.object(shape).noUnknown().strict().required();
const text = (max: number) => y.string().max(max);
const id = () => text(200).min(1).required();
const uuid = () => y.string().matches(UUID).required();
const day = () => y.string().matches(DAY).required();
const pick = <T extends string>(values: readonly T[]) => y.string<T>().oneOf(values).required();
const nothing = y.mixed().test('nothing', (value) => value === undefined);

export const NOTE_MAX = 500;
export const MESSAGE_MAX = 2000;
export const PRESENCE_MAX = 140;
export const CLAIM_MINUTES = 960;
export const NAME_MAX = 120;
export const OPACITIES = [100, 90, 80, 70] as const;

export const OPEN = ['verify', 'portal', 'myTime', 'downloads', 'support'] as const;
export const PERMISSIONS = ['screen', 'accessibility', 'camera', 'location'] as const satisfies readonly PermissionKind[];

export const schemas = {
  'look.find': object({ link: y.string().matches(LINK, { excludeEmptyString: true }).defined() }),
  'signIn.start': nothing,
  'signIn.cancel': nothing,
  'signIn.openAgain': nothing,
  'signOut': nothing,
  'consent.answer': object({ version: id(), answer: pick(['accept', 'decline', 'withdraw']), name: text(NAME_MAX).defined() }),
  'record.start': object({ project: id().nullable().defined(), task: id().nullable().defined(), note: text(NOTE_MAX).defined() }),
  'record.pause': nothing,
  'record.resume': nothing,
  'record.stop': nothing,
  'presence.set': object({ state: pick(PRESENCES), note: text(PRESENCE_MAX).defined() }),
  'timeZone.set': object({ timeZone: text(100).defined() }),
  'time.days': object({ from: day(), to: day() }),
  'time.day': object({ day: day() }),
  'time.save': object({ from: day(), to: day() }),
  'earnings': nothing,
  'shot.delete': object({ id: uuid() }),
  'shot.last': nothing,
  'shot.picture': object({ id: uuid(), size: pick(['thumb', 'full']) }),
  'attendance.get': nothing,
  'attendance.mark': object({ status: id(), note: text(NOTE_MAX).defined(), place: y.boolean().required() }),
  'places.list': object({ day: day() }),
  'place.open': object({ latitude: y.number().min(-90).max(90).required(), longitude: y.number().min(-180).max(180).required() }),
  'claims.list': nothing,
  'claims.add': object({
    id: uuid(), day: day(), from: y.string().matches(TIME, { excludeEmptyString: true }).defined(), minutes: y.number().integer().min(1).max(CLAIM_MINUTES).required(),
    reason: id(), project: id().nullable().defined(), task: id().nullable().defined(), note: text(NOTE_MAX).min(3).required(),
  }),
  'claims.withdraw': object({ id: uuid() }),
  'messages.list': nothing,
  'messages.send': object({ id: uuid(), text: text(MESSAGE_MAX).required() }),
  'messages.read': object({ upTo: y.number().integer().min(0).required() }),
  'notice.seen': object({ id: id() }),
  'notices.list': object({ before: y.number().integer().min(0).nullable().defined() }),
  'prefs.set': object({
    theme: y.string<ThemeChoice>().oneOf(['light', 'dark', 'system']), sound: y.boolean(), openAtLogin: y.boolean(), progress: y.string<Prefs['progress']>().oneOf(['bar', 'ring']),
    background: y.boolean(), autoUpdate: y.boolean(), opacity: y.number().oneOf(OPACITIES),
  }),
  'permission.open': object({ kind: pick(PERMISSIONS) }),
  'permission.check': nothing,
  'update.check': nothing,
  'update.download': nothing,
  'update.install': nothing,
  'open': object({ what: pick(OPEN) }),
  'closing.answer': object({ answer: pick(['background', 'quit', 'stay']) }),
  'state': nothing,
} as const;

export type Command = keyof typeof schemas;
type Plain<T> = T extends object ? { [K in keyof T]: T[K] } : undefined;
export type Payload<C extends Command> = C extends NothingCommand ? undefined : Plain<y.InferType<(typeof schemas)[C]>>;
type NothingCommand = { [C in Command]: (typeof schemas)[C] extends typeof nothing ? C : never }[Command];

/** The newest pictures of this session, as data addresses. They are in memory only. */
export type LastShot = { takenAt: number; pictures: string[] };

/** What the commands answer; the others answer nothing, their result arrives with the next snapshot. */
export type Answers = {
  'time.days': Days;
  'time.day': DayDetail;
  /** False when the person did not choose a file. */
  'time.save': boolean;
  'earnings': Earnings;
  'shot.last': LastShot | null;
  /** A data address. The app keeps no copy. */
  'shot.picture': string;
  'attendance.get': Attendance;
  /** `placed` is false when the system did not say where the computer is. */
  'attendance.mark': { placed: boolean };
  'places.list': KeptPlace[];
  'notices.list': PastNotice[];
  'claims.list': Claim[];
  'messages.list': Messages;
  'state': Snapshot;
};
export type Answer<C extends Command> = C extends keyof Answers ? Answers[C] : void;

/** A failed command as a window gets it: a sentence for the person and, for a form, one per field. */
export type Failure = { code: string; message: string; fields: Record<string, string> };
export type Reply<T = unknown> = { ok: true; value: T } | { ok: false; error: Failure };

/** The only things a window can reach (`window.dashapp`). */
export type Bridge = {
  call: (command: Command, payload?: unknown) => Promise<Reply>;
  onState: (listener: (state: Snapshot) => void) => () => void;
};

export const isCommand = (value: unknown): value is Command => typeof value === 'string' && Object.hasOwn(schemas, value);

// ── Forms ────────────────────────────────────────────────────────────────────────────────────────────────────────────

/** The texts are read when a value is checked, so they follow the language. */
export const forms = {
  link: () => y.object({ link: y.string().trim().lowercase().matches(LINK, { message: t('signIn.linkWrong'), excludeEmptyString: true }).default('') }),
  work: () => y.object({ project: y.string().default(''), task: y.string().default(''), note: y.string().trim().max(NOTE_MAX, t('record.noteLong')).default('') }),
  consent: (named: boolean) => y.object({ name: y.string().trim().min(named ? 2 : 0, t('consent.nameMissing')).max(NAME_MAX, t('consent.nameLong')).default('') }),
  presence: () => y.object({ state: pick(PRESENCES), note: y.string().trim().max(PRESENCE_MAX, t('presence.noteLong')).default('') }),
  attendance: () => y.object({ status: y.string().required(t('attendance.statusWrong')), note: y.string().trim().max(NOTE_MAX, t('attendance.noteLong')).default(''), place: y.boolean().default(false) }),
  message: () => y.object({ text: y.string().trim().required(t('messages.empty')).max(MESSAGE_MAX, t('messages.long')) }),
  claim: (from: string, to: string, shownFrom: string, shownTo: string) => y.object({
    day: y.string().required(t('away.dayWrong', { from: shownFrom, to: shownTo })).test('range', t('away.dayWrong', { from: shownFrom, to: shownTo }), (value) => value >= from && value <= to),
    from: y.string().trim().matches(TIME, { message: t('away.fromWrong'), excludeEmptyString: true }).default(''),
    minutes: y.number().transform((value: unknown, typed: unknown) => (typed === '' ? undefined : value)).typeError(t('away.minutesWrong')).required(t('away.minutesWrong'))
      .integer(t('away.minutesWrong')).min(1, t('away.minutesWrong')).max(CLAIM_MINUTES, t('away.minutesWrong')),
    reason: y.string().required(t('away.reasonWrong')),
    project: y.string().default(''),
    task: y.string().default(''),
    note: y.string().trim().min(3, t('away.noteShort')).max(NOTE_MAX, t('away.noteLong')).required(t('away.noteShort')),
  }),
};
