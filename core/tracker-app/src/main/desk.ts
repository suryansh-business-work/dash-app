import { createHash, randomUUID } from 'node:crypto';
import { join } from 'node:path';
import type { LastShot } from '../shared/commands.ts';
import type { EndReason, Presence, PresenceState, Settings } from '../shared/api.ts';
import type { PauseReason } from '../shared/state.ts';
import { t, tn, type TextKey } from '../shared/texts.ts';
import type { DeviceApi } from './api/device.ts';
import { ApiError } from './api/errors.ts';
import type { Heart } from './heart.ts';
import type { Machine } from './machine.ts';
import { Places } from './places.ts';
import { Outbox } from './record/outbox.ts';
import { Recorder, type Work } from './record/recorder.ts';
import { Sender } from './record/sender.ts';
import { scheduleNow } from './schedule.ts';
import { park, queueDir, unpark, type Who } from './store/account.ts';
import { removeFile } from './store/files.ts';
import type { Log } from './store/log.ts';

/** What was worked on last, and the working time of the schedule in which the person stopped by hand. */
export type Habits = { work: Work; stoppedIn: string };

export type DeskDeps = {
  dir: string; who: Who; api: DeviceApi; heart: Heart; machine: Machine; log: Log; random: () => number;
  habits: () => Habits;
  setHabits: (change: Partial<Habits>) => void;
  /** The person wants to hear a screenshot. */
  sound: () => boolean;
  tell: (key: TextKey, text?: string) => void;
  onSignedOut: (error: ApiError) => void;
  onChange: () => void;
};

/** How long before the end of the working time the person is told. */
const ANNOUNCE_MS = 5 * 60_000;

/**
 * The recording of the person who is signed in: what is recorded, what waits to be sent, and the rules that start, pause
 * and stop it. Every way to record leads through `#demand` or `heart.may`: consent, the server's word and the 24 hours.
 */
export class Desk {
  readonly outbox: Outbox;
  readonly recorder: Recorder;
  readonly sender: Sender;
  #deps: DeskDeps;
  #queue: string;
  #places: Places;
  #window: string | null = null;
  #lockedAt = 0;
  /** The working time whose end was announced. */
  #announced: string | null = null;
  /** The newest pictures, so that the person can see what was taken. Never written to the disk by this. */
  #last: { session: string; takenAt: number; pictures: { id: string; bytes: Uint8Array }[] } | null = null;

  constructor(deps: DeskDeps) {
    const { dir, who, api, heart, machine, log, random, onSignedOut, onChange } = deps;
    this.#deps = deps;
    this.#queue = queueDir(join(dir, 'queue'), who);
    unpark(this.#queue);
    this.outbox = new Outbox(this.#queue, log, machine.clock.now());
    this.recorder = new Recorder({
      clock: machine.clock, outbox: this.outbox, log, counter: machine.counter, front: machine.front, idleMs: machine.idleMs, random, newId: randomUUID,
      settings: () => heart.answer!.settings, dayEndsAt: () => heart.today!.endsAt,
      file: join(dir, 'in-progress.json'), onShot: (session, at) => void this.#shoot(session, at),
    });
    this.sender = new Sender({
      api, outbox: this.outbox, now: machine.clock.now, random, log, syncMs: () => (heart.answer?.settings.syncMinutes ?? 5) * 60_000,
      onToday: (today, offset) => heart.setToday(today, offset), onSignedOut, onChange,
    });
    this.#places = new Places(machine);
  }

  // ── What the person does ───────────────────────────────────────────────────────────────────────────────────────────

  /** Starts, or goes over to another project or task. */
  async start(work: Work): Promise<void> {
    this.#demand();
    await this.#workAgain();
    this.#deps.setHabits({ work });
    if (this.recorder.state === 'stopped') this.recorder.start(work);
    else this.recorder.switchTo(work);
    this.sender.nudge();
  }

  async resume(): Promise<void> {
    this.#demand();
    await this.#workAgain();
    this.recorder.resume();
  }

  /** By hand: the schedule does not start again in this working time. */
  stopByHand(): void {
    this.#deps.setHabits({ stoppedIn: this.#window ?? '' });
    this.stop('stopped');
  }

  stop(reason: EndReason): void {
    this.#last = null;
    this.recorder.stop(reason);
    this.sender.nudge();
  }

  async setPresence(state: PresenceState, note: string): Promise<void> {
    const { presence } = await this.#deps.api.presence(state, note);
    this.#deps.heart.setPresence(presence);
    this.followPresence(presence);
  }

  /** Any state but "working" pauses; going back to work goes on. */
  followPresence({ state }: Presence): void {
    if (state !== 'working') this.recorder.pause('presence');
    else if (this.recorder.pauseReason === 'presence' && this.#deps.heart.may.ok) this.recorder.resume();
  }

  /** Refuses with the reason when nothing may be recorded now. */
  #demand(): void {
    const { ok, code, message } = this.#deps.heart.may;
    if (!ok) throw new ApiError(403, String(code), message ?? t(code === 'offline' ? 'paused.offline' : 'record.may'));
    if (this.#deps.machine.locked()) throw new ApiError(403, 'locked', t('paused.locked'));
  }

  /** Who records is working: this ends a lunch or a break, also when the server cannot be told right now. */
  async #workAgain(): Promise<void> {
    const { heart, api, machine } = this.#deps;
    if (heart.answer!.presence.state === 'working') return;
    const working: Presence = { state: 'working', note: '', since: machine.clock.now() };
    heart.setPresence(await api.presence('working', '').then(({ presence }) => presence, () => working));
  }

  // ── What happens by itself ─────────────────────────────────────────────────────────────────────────────────────────

  tick(): void {
    const { heart } = this.#deps;
    const settings = heart.answer?.settings;
    if (settings) {
      this.#guard(settings.idle);
      this.#followSchedule(settings.schedule);
      this.#record();
      const session = this.recorder.state === 'recording' ? this.recorder.sessionId : null;
      void this.#places.tick(settings.location, session, this.outbox, () => this.recorder.state === 'recording' && this.recorder.sessionId === session);
    }
    void heart.tick();
    this.sender.tick();
  }

  #record(): void {
    const before = this.recorder.state;
    this.recorder.tick();
    if (before === 'recording' && this.recorder.state === 'paused') this.#deps.tell('told.paused', t('paused.idle'));
  }

  /** The computer sleeps; `at` is the last moment the app ran. */
  slept(at: number): void {
    if (this.recorder.state === 'recording') {
      this.recorder.pause('sleep', at);
      this.#deps.tell('told.paused', t('paused.sleep'));
    }
    this.#deps.heart.soon();
  }

  /** The computer's clock was changed by `ms`. */
  shift(ms: number): void {
    this.outbox.shift(ms);
    this.recorder.shift(ms);
    this.sender.shift(ms);
    this.#lockedAt += ms;
  }

  /** Nothing is recorded on a locked screen, nor after a day without the server. */
  #guard({ pauseMinutes }: Settings['idle']): void {
    const { machine, heart, tell } = this.#deps;
    const { recorder } = this;
    const locked = machine.locked();
    const now = machine.clock.now();
    if (recorder.state === 'recording') {
      if (locked) {
        this.#lockedAt = now;
        recorder.pause('locked');
      } else if (!heart.may.ok) {
        this.#pauseAloud('offline');
      }
      return;
    }
    if (locked || recorder.pauseReason !== 'locked') return;
    // Back soon: go on. After a longer time the person is asked, as after any other absence.
    if (heart.may.ok && (pauseMinutes === 0 || now - this.#lockedAt < pauseMinutes * 60_000)) {
      recorder.resume();
      tell('told.unlocked');
    } else {
      recorder.askAs('idle');
    }
  }

  #pauseAloud(reason: PauseReason & 'offline'): void {
    this.recorder.pause(reason);
    this.#deps.tell('told.paused', t(`paused.${reason}`));
  }

  #followSchedule(schedule: Settings['schedule']): void {
    const { heart, machine, habits, tell } = this.#deps;
    const key = scheduleNow(schedule, machine.clock.now(), heart.answer!.person.timeZone);
    this.#announceEnd(schedule, key);
    // A start that is not possible yet is tried again with the next tick.
    if (key === this.#window || (key && (!heart.may.ok || machine.locked()))) return;
    const before = this.#window;
    this.#window = key;
    const stopped = this.recorder.state === 'stopped';
    if (before && !key && !stopped) {
      this.stop('schedule');
      tell('told.scheduleStop', heart.answer!.settings.offComputer.enabled ? t('told.claimRest') : '');
    }
    if (key && stopped && key !== habits().stoppedIn && !heart.today!.dayOff) {
      tell('told.scheduleStart');
      void this.start(habits().work);
    }
  }

  #announceEnd(schedule: Settings['schedule'], key: string | null): void {
    const { heart, machine, tell } = this.#deps;
    if (!key || key === this.#announced || this.recorder.state === 'stopped') return;
    if (scheduleNow(schedule, machine.clock.now() + ANNOUNCE_MS, heart.answer!.person.timeZone) === key) return;
    this.#announced = key;
    tell('told.scheduleSoon', t('told.scheduleSoonText', { time: schedule.stop }));
  }

  async #shoot(session: string, at: number): Promise<void> {
    const { machine, heart, log, sound, onChange } = this.#deps;
    const { recorder, outbox } = this;
    const { screenshots, webcam } = heart.answer!.settings;
    const pictures = await machine.pictures(screenshots, webcam.enabled ? webcam.corner : null);
    // Paused, stopped or locked while the picture was taken: it is thrown away.
    if (recorder.state !== 'recording' || recorder.sessionId !== session || machine.locked()) return;
    const taken = pictures.map((picture) => ({ id: randomUUID(), ...picture }));
    const kept = taken.filter(({ id, width, height, bytes, thumb, webcam: photo }, index) => outbox.putShot({
      id, session, takenAt: at, screen: index + 1, width, height, size: bytes.length,
      sha256: createHash('sha256').update(bytes).digest('hex'), blurred: screenshots.blur, webcam: photo, thumb: Buffer.from(thumb).toString('base64'),
    }, bytes));
    log('shot.taken', { screens: kept.length });
    if (kept.length === 0) return;
    recorder.shotTaken(at);
    this.#last = { session, takenAt: at, pictures: kept };
    machine.notify(t('told.shot'), tn('told.shotText', kept.length), screenshots.sound && sound());
    onChange();
  }

  /** What was photographed last in the session that is open. */
  get lastShot(): LastShot | null {
    if (!this.#last || this.#last.session !== this.recorder.sessionId) return null;
    const { takenAt, pictures } = this.#last;
    return { takenAt, pictures: pictures.map(({ bytes }) => `data:image/jpeg;base64,${Buffer.from(bytes).toString('base64')}`) };
  }

  /** The person deleted a screenshot: the copy in memory goes too. */
  forgetShot(id: string): void {
    if (this.#last?.pictures.some((picture) => picture.id === id)) this.#last = null;
  }

  // ── The end ────────────────────────────────────────────────────────────────────────────────────────────────────────

  /** Waits for the last items to be sent, but not for ever. */
  async sendLast(ms: number): Promise<void> {
    if (this.outbox.sendable === 0) return;
    await Promise.race([this.sender.flush(), new Promise((done) => setTimeout(done, ms).unref())]);
  }

  /** What was not sent waits for the same person to come back. */
  leave(): void {
    this.recorder.stop('other');
    if (this.outbox.sendable > 0) park(this.#queue, this.#deps.machine.clock.now());
    else removeFile(this.#queue);
  }
}
