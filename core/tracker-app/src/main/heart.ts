import { join } from 'node:path';
import type { ConsentText, DeviceFacts, Heartbeat, HeartbeatAnswer, Project, Today } from '../shared/api.ts';
import { DAY, dayIn } from '../shared/time.ts';
import type { DeviceApi } from './api/device.ts';
import { ApiError } from './api/errors.ts';
import { JsonFile } from './store/files.ts';
import { reasonOf, type Log } from './store/log.ts';

const EVERY_MS = 60_000;
/** Without a network the app records for this long after the last heartbeat that allowed it. */
const OFFLINE_MS = DAY;

type Kept = {
  answer: HeartbeatAnswer | null;
  /** When a heartbeat last said that this computer may record. */
  allowedAt: number;
  consent: ConsentText | null;
  projects: { version: string; list: Project[]; defaultProject?: string | null };
};

const EMPTY: Kept = { answer: null, allowedAt: 0, consent: null, projects: { version: '', list: [] } };

export type HeartDeps = {
  dir: string; api: DeviceApi; now: () => number; log: Log;
  facts: () => DeviceFacts;
  /** What the app is doing right now. */
  body: () => Pick<Heartbeat, 'state' | 'sessionId' | 'waiting'>;
  onAnswer: (answer: HeartbeatAnswer, before: HeartbeatAnswer | null) => void;
  onSignedOut: (error: ApiError) => void;
  onChange: () => void;
};

export type May = { ok: boolean; code: string | null; message: string | null };

/** Asks the server every minute what holds now, and keeps its last answer for the time without a network. */
export class Heart {
  #deps: HeartDeps;
  #kept: JsonFile<Kept>;
  #nextAt = 0;
  #beating = false;
  /** Counts the people who signed in: an answer that was asked for by the one before is thrown away. */
  #turn = 0;
  #facts = '';
  /** The last try reached the server. */
  reached = true;

  constructor(deps: HeartDeps) {
    this.#deps = deps;
    this.#kept = new JsonFile(join(deps.dir, 'last-answer.json'), EMPTY);
  }

  get answer(): HeartbeatAnswer | null {
    return this.#kept.value.answer;
  }

  get consent(): ConsentText | null {
    return this.#kept.value.consent;
  }

  get projects(): Project[] {
    return this.#kept.value.projects.list;
  }

  get defaultProject(): string | null {
    return this.#kept.value.projects.defaultProject ?? null;
  }

  /** Whether the app may record now: the server allowed it, the text is accepted, and that is not older than a day. */
  get may(): May {
    const { answer, allowedAt } = this.#kept.value;
    if (!answer) return { ok: false, code: 'waiting', message: null };
    if (!answer.mayRecord.ok) return answer.mayRecord;
    if (!answer.consent.accepted) return { ok: false, code: 'consent', message: null };
    if (Math.abs(this.#deps.now() - allowedAt) > OFFLINE_MS) return { ok: false, code: 'offline', message: null };
    return answer.mayRecord;
  }

  /** The day's numbers; a day that ended since the last answer starts again at zero. */
  get today(): Today | null {
    const { answer } = this.#kept.value;
    if (!answer) return null;
    const { today, person } = answer;
    const now = this.#deps.now();
    if (now < today.endsAt) return today;
    const endsAt = today.endsAt + Math.floor((now - today.endsAt) / DAY + 1) * DAY;
    return { ...today, day: dayIn(now, person.timeZone), endsAt, activeMs: 0, idleMs: 0, offComputerMs: 0, present: false, dayOff: null };
  }

  setToday(today: Today, clockOffsetMs: number): void {
    this.#change({ today: onOurClock(today, clockOffsetMs) });
  }

  setPresence(presence: HeartbeatAnswer['presence']): void {
    this.#change({ presence });
  }

  dropNotice(id: string): void {
    this.#change({ notices: this.answer!.notices.filter((notice) => notice.id !== id) });
  }

  setUnread(unreadMessages: number): void {
    this.#change({ unreadMessages });
  }

  #change(change: Partial<HeartbeatAnswer>): void {
    if (this.answer) this.#kept.set({ answer: { ...this.answer, ...change } });
  }

  shift(ms: number): void {
    this.#kept.set({ allowedAt: this.#kept.value.allowedAt + ms });
    if (this.answer) this.setToday(this.answer.today, -ms);
    this.soon();
  }

  /** Forgets the person who signed out. */
  clear(): void {
    this.#kept.set(EMPTY);
    this.#facts = '';
    this.#nextAt = 0;
    this.#beating = false;
    this.#turn += 1;
  }

  /** The next tick asks at once. */
  soon(): void {
    this.#nextAt = 0;
  }

  async tick(): Promise<void> {
    if (this.#deps.now() >= this.#nextAt) await this.beat();
  }

  async beat(): Promise<void> {
    if (this.#beating) return;
    const { api, now, facts, body, log, onAnswer, onSignedOut, onChange } = this.#deps;
    this.#beating = true;
    this.#nextAt = now() + EVERY_MS;
    const turn = this.#turn;
    const device = facts();
    const known = JSON.stringify(device);
    try {
      const given = await api.heartbeat({ clientNow: now(), ...body(), ...(known !== this.#facts && { device }) });
      if (turn !== this.#turn) return;
      const answer = { ...given, today: onOurClock(given.today, given.clockOffsetMs) };
      this.reached = true;
      this.#facts = known;
      const before = this.answer;
      this.#kept.set({ answer, ...(answer.mayRecord.ok && { allowedAt: now() }) });
      onAnswer(answer, before);
      await this.#refresh(answer);
    } catch (error) {
      if (turn !== this.#turn) return;
      if (error instanceof ApiError && error.signedOut) {
        onSignedOut(error);
      } else {
        this.reached = false;
        log('heartbeat.failed', { reason: reasonOf(error) });
      }
    } finally {
      if (turn === this.#turn) this.#beating = false;
    }
    onChange();
  }

  /** The projects and the consent text, each only when its version changed. */
  async #refresh({ projectsVersion, consent }: HeartbeatAnswer): Promise<void> {
    if (this.consent?.version !== consent.version) await this.loadConsent();
    if (this.#kept.value.projects.version !== projectsVersion) {
      const { version, projects, defaultProject } = await this.#deps.api.projects();
      this.#kept.set({ projects: { version, list: projects, defaultProject } });
    }
  }

  async loadConsent(): Promise<void> {
    this.#kept.set({ consent: await this.#deps.api.consent() });
  }

  setConsent({ accepted, acceptedAt }: { accepted: boolean; acceptedAt: number | null }): void {
    this.#change({ consent: { ...this.answer!.consent, accepted, acceptedAt } });
  }
}

/** The end of the day on this computer's clock, which may differ from the server's. */
const onOurClock = (today: Today, clockOffsetMs: number): Today => ({ ...today, endsAt: today.endsAt - clockOffsetMs });
