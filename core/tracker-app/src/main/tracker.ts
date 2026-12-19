import { randomUUID } from 'node:crypto';
import { join } from 'node:path';
import type { ConsentReply, DeviceFacts, Heartbeat, HeartbeatAnswer, Platform, Today } from '../shared/api.ts';
import type { Permission, Prefs, Recording, Snapshot, Told } from '../shared/state.ts';
import { t, type TextKey } from '../shared/texts.ts';
import { DAY, HOUR } from '../shared/time.ts';
import { deviceApi, type DeviceApi } from './api/device.ts';
import { ApiError } from './api/errors.ts';
import { Http, type Fetch } from './api/http.ts';
import { Desk, type Habits } from './desk.ts';
import type { Addresses } from './env.ts';
import { Heart } from './heart.ts';
import type { Machine } from './machine.ts';
import type { Work } from './record/recorder.ts';
import { ClockWatch } from './record/watch.ts';
import { SignIn, type Connected } from './signIn.ts';
import { Account, dropOldQueues, type Vault, type Who } from './store/account.ts';
import { JsonFile } from './store/files.ts';
import { reasonOf, type Log } from './store/log.ts';
import { Updater } from './updater.ts';

export type TrackerOptions = {
  dir: string; version: string; platform: Platform; arch: string;
  addresses: Addresses; machine: Machine; vault: Vault; fetch: Fetch; log: Log; random: () => number;
  /** There is a new state for the windows and the tray. */
  onState: () => void;
};

/** What this installation remembers. `machineId` is random, never a serial number. */
type Kept = Prefs & Habits & { machineId: string; toldHidden: boolean };

const NO_RECORDING: Recording = {
  state: 'stopped', pause: null, idle: false, startedAt: null, activeMs: 0, project: null, task: null, note: '', keys: 0, clicks: 0, lastShotAt: null,
};
const SIGNED_OUT = { ok: false, code: 'signed-out', message: null };
/** How long signing out and quitting wait for the last items to be sent. */
const LAST_SEND_MS = 15_000;

/**
 * The whole app without its windows: who is signed in, what the server says, and the state the windows show. Everything
 * that depends on time happens in `tick`, once a second.
 */
export class Tracker {
  readonly api: DeviceApi;
  readonly signIn: SignIn;
  readonly heart: Heart;
  readonly updater: Updater;
  #options: TrackerOptions;
  #account: Account;
  #kept: JsonFile<Kept>;
  #desk: Desk | null = null;
  #watch: ClockWatch;
  #online = true;
  #nextPurge = 0;
  #permissions: Permission[] = [];
  #notified = new Set<string>();
  #signedOut: string | null = null;
  #told: Told | null = null;
  /** The person wants to close the window while time is recorded. */
  closing = false;

  constructor(options: TrackerOptions) {
    this.#options = options;
    const { dir, machine, vault, fetch, log, version, platform, arch, addresses, onState } = options;
    const { now } = machine.clock;
    this.#kept = new JsonFile<Kept>(join(dir, 'settings.json'), {
      theme: 'system', sound: true, openAtLogin: false, login: '', progress: 'bar', background: true, autoUpdate: true, opacity: 100,
      machineId: randomUUID(), work: { project: null, task: null, note: '' }, stoppedIn: '', toldHidden: false,
    });
    this.#kept.set({});
    this.#account = new Account(dir, vault);
    this.api = deviceApi(new Http({ base: addresses.tracker, version, platform, fetch, now, token: () => this.#account.token }));
    const common = { api: this.api, now, log, facts: () => this.#facts(), onChange: onState };
    this.signIn = new SignIn({ ...common, fetch, signInUrl: addresses.signIn, openUrl: machine.openUrl, onConnected: (answer) => this.#connected(answer) });
    this.heart = new Heart({
      ...common, dir, body: () => this.#doing(), onAnswer: (answer, before) => this.#answered(answer, before), onSignedOut: (error) => this.signedOutBy(error),
    });
    this.updater = new Updater({ ...common, dir: join(dir, 'updates'), fetch, target: { platform, arch, version }, openInstaller: machine.openInstaller, auto: () => this.prefs.autoUpdate });
    this.#watch = new ClockWatch(machine.clock);
    const { who } = this.#account;
    if (who) this.#sitDown(who);
    else this.heart.clear();
  }

  // ── State ──────────────────────────────────────────────────────────────────────────────────────────────────────────

  /** The recording of the person who is signed in. Throws when nobody is. */
  get desk(): Desk {
    if (!this.#desk) throw new ApiError(401, 'signed-out', t('error.signedOut'));
    return this.#desk;
  }

  get signedIn(): Who | null {
    return this.#account.who;
  }

  get prefs(): Prefs {
    const { theme, sound, openAtLogin, login, progress, background, autoUpdate, opacity } = this.#kept.value;
    return { theme, sound, openAtLogin, login, progress, background, autoUpdate, opacity };
  }

  /** What was worked on last. */
  get work(): Work {
    return this.#kept.value.work;
  }

  /** Time is recorded, or a session waits to go on. */
  get busy(): boolean {
    return this.#recording.state !== 'stopped';
  }

  get #recording(): Recording {
    return this.#desk?.recorder.view() ?? NO_RECORDING;
  }

  snapshot(): Snapshot {
    const { version, platform, vault, machine } = this.#options;
    const { signIn, updater, heart, signedIn } = this;
    const { answer } = heart;
    return {
      version, platform, now: machine.clock.now(), prefs: this.prefs, keyStore: vault.available(), diskFull: this.#desk?.outbox.broken ?? false,
      phase: this.#phase(), look: signIn.look, pairing: signIn.state, signedOut: this.#signedOut,
      account: signedIn && { person: signedIn.person, org: signedIn.org },
      online: machine.online() && heart.reached,
      mayRecord: signedIn ? heart.may : SIGNED_OUT,
      consent: heart.consent, projects: heart.projects, defaultProject: heart.defaultProject, today: this.today, ...fromAnswer(answer),
      recording: this.#recording, work: this.work, waiting: this.#waiting(), lastSentAt: this.#desk?.sender.lastSentAt ?? null,
      permissions: this.#permissions, update: updater.state, told: this.#told, closing: this.closing,
    };
  }

  #phase(): Snapshot['phase'] {
    if (!this.signedIn) return 'signed-out';
    const { answer } = this.heart;
    if (!answer) return 'waiting';
    return answer.consent.accepted ? 'ready' : 'consent';
  }

  /** The server's numbers of today, and what it does not know yet: what waits to be sent and the interval that is open. */
  get today(): Today | null {
    const { today } = this.heart;
    if (!today || !this.#desk) return null;
    const { outbox, recorder } = this.#desk;
    const parts = [...outbox.list('interval').map(({ body }) => body), recorder.open].filter(({ startedAt }) => startedAt >= today.endsAt - DAY);
    const sum = (key: 'activeMs' | 'idleMs') => parts.reduce((total, part) => total + part[key], today[key]);
    return { ...today, activeMs: sum('activeMs'), idleMs: sum('idleMs') };
  }

  #waiting(): Snapshot['waiting'] {
    const count = (kind: 'interval' | 'shot') => this.#desk?.outbox.list(kind).length ?? 0;
    return { intervals: count('interval'), screenshots: count('shot') };
  }

  #facts(): DeviceFacts {
    return { ...this.#options.machine.facts(), machineId: this.#kept.value.machineId, appVersion: this.#options.version };
  }

  #doing(): Pick<Heartbeat, 'state' | 'sessionId' | 'waiting'> {
    const { recorder } = this.desk;
    const waiting = this.#waiting();
    if (!recorder.sessionId) return { state: 'stopped', waiting };
    if (recorder.idle || recorder.pauseReason === 'idle') return { state: 'idle', sessionId: recorder.sessionId, waiting };
    return { state: recorder.pauseReason ? 'paused' : 'recording', sessionId: recorder.sessionId, waiting };
  }

  // ── Signing in and out ─────────────────────────────────────────────────────────────────────────────────────────────

  #connected({ token, person, org, portalUrl }: Connected): void {
    const who = { person, org, portalUrl };
    this.heart.clear();
    this.#account.connect(token, who);
    this.#signedOut = null;
    this.#rememberLogin(who);
    this.#sitDown(who);
    this.#options.log('sign-in.done');
    void this.heart.beat();
  }

  /** The organization's own login page opens at the next sign-in. */
  #rememberLogin({ org }: Pick<Who, 'org'>): void {
    if (org.login && org.login !== this.prefs.login) this.#kept.set({ login: org.login });
  }

  #sitDown(who: Who): void {
    const { dir, machine, log, random, onState } = this.#options;
    this.#desk = new Desk({
      dir, who, api: this.api, heart: this.heart, machine, log, random,
      habits: () => this.#kept.value, setHabits: (change) => this.#kept.set(change), sound: () => this.prefs.sound,
      tell: (key, text) => this.#tell(key, text), onSignedOut: (error) => this.signedOutBy(error), onChange: onState,
    });
    this.checkPermissions();
  }

  /** `reason` is for the sign-in page, when the person did not ask for this in so many words. */
  async signOut(reason: string | null = null): Promise<void> {
    const { desk } = this;
    desk.recorder.stop('stopped');
    await desk.sendLast(LAST_SEND_MS);
    await this.api.signOut().catch((error: unknown) => this.#options.log('sign-out.not-told', { reason: reasonOf(error) }));
    if (this.#desk) this.#leave(reason, false);
  }

  /** Any call may find out that the sign-in ended. */
  signedOutBy(error: ApiError): void {
    if (!this.#desk) return;
    const recorded = this.busy;
    const reason = error.message || t('error.signedOut');
    this.#leave(reason, true);
    if (recorded) this.#tell('told.signedOut', reason);
  }

  #leave(reason: string | null, byServer: boolean): void {
    this.#desk?.leave();
    this.#desk = null;
    this.#account.forget();
    this.heart.clear();
    this.#signedOut = reason;
    this.closing = false;
    this.#options.log('signed-out', { byServer });
    this.#options.onState();
  }

  /** Before the app ends: closes what is recorded and gives the last items a moment to leave. */
  async quit(): Promise<void> {
    this.shutDown();
    await this.#desk?.sendLast(LAST_SEND_MS);
  }

  /** The system shuts down: there is time for the disk only. */
  shutDown(): void {
    this.#desk?.recorder.stop('quit');
  }

  // ── The server's answers ───────────────────────────────────────────────────────────────────────────────────────────

  #answered(answer: HeartbeatAnswer, before: HeartbeatAnswer | null): void {
    const { person, org, session, update, notices } = answer;
    const { desk } = this;
    this.#account.update({ person, org });
    this.#rememberLogin(answer);
    this.checkPermissions();
    const { ok, message } = this.heart.may;
    if (!ok && this.busy) {
      desk.stop('other');
      this.#tell('told.refused', message ?? '');
    } else if (session?.endedAt && session.id === desk.recorder.sessionId) {
      desk.stop('other');
      this.#tell(session.endReason === 'other-device' ? 'told.otherDevice' : 'told.ended');
    }
    desk.followPresence(answer.presence);
    if (answer.unreadMessages > (before?.unreadMessages ?? 0)) this.#tell('told.message');
    for (const { id, title, text } of notices.filter((notice) => !this.#notified.has(notice.id))) {
      this.#notified.add(id);
      this.#options.machine.notify(title, text);
    }
    const { state } = this.updater;
    if (update.available && (update.version !== state.version || update.required !== state.required)) this.updater.soon();
  }

  /** Who does not agree is signed out: there is nothing to do here without a yes. */
  async answerConsent(version: string, answer: ConsentReply, name: string): Promise<void> {
    if (answer !== 'accept') this.desk.stop('other');
    try {
      this.heart.setConsent(await this.api.answerConsent(version, answer, name));
    } catch (error) {
      if (error instanceof ApiError && error.status === 409) await this.heart.loadConsent();
      // The organization began to ask for names a moment ago: the next answer of the server says so.
      if (error instanceof ApiError && error.status === 422) await this.heart.beat();
      throw error;
    }
    if (answer === 'decline') return this.signOut(t('consent.declined'));
    await this.heart.beat();
  }

  // ── Time passes ────────────────────────────────────────────────────────────────────────────────────────────────────

  tick(): void {
    this.#followClock();
    this.#followNetwork();
    void this.signIn.tick();
    void this.updater.tick();
    this.#desk?.tick();
    this.#purge();
    this.#options.onState();
  }

  #followClock(): void {
    const { shift, gap, last } = this.#watch.look();
    if (shift !== 0) {
      this.#options.log('clock.changed', { seconds: Math.round(shift / 1000) });
      this.#desk?.shift(shift);
      this.heart.shift(shift);
      this.updater.shift(shift);
    }
    if (gap > 0) this.#desk?.slept(last);
  }

  /** The system says that it goes to sleep now. */
  sleep(): void {
    this.#desk?.slept(this.#options.machine.clock.now());
  }

  #followNetwork(): void {
    const online = this.#options.machine.online();
    if (online && !this.#online) {
      this.#desk?.sender.retry();
      this.heart.soon();
    }
    this.#online = online;
  }

  #purge(): void {
    const now = this.#options.machine.clock.now();
    if (now < this.#nextPurge) return;
    this.#nextPurge = now + HOUR;
    this.#desk?.outbox.prune(now);
    dropOldQueues(join(this.#options.dir, 'queue'), now);
  }

  // ── Small things ───────────────────────────────────────────────────────────────────────────────────────────────────

  /** Says something that happened by itself, in the window and as a message of the system. */
  #tell(key: TextKey, text = ''): void {
    const { machine } = this.#options;
    this.#told = { key, text: text ? `${t(key)}. ${text}` : t(key), at: machine.clock.now() };
    machine.notify(t(key), text);
  }

  checkPermissions(): void {
    const settings = this.heart.answer?.settings;
    if (settings) this.#permissions = this.#options.machine.permissions(settings);
  }

  setPrefs(change: Partial<Prefs>): void {
    this.#kept.set(change);
    if (change.openAtLogin !== undefined) this.#options.machine.setOpenAtLogin(change.openAtLogin);
  }

  /** The window was closed for the first time: where did the app go? */
  tellHidden(): void {
    if (this.#kept.value.toldHidden) return;
    this.#kept.set({ toldHidden: true });
    this.#options.machine.notify(t('told.hidden'), t('told.hiddenText'));
  }
}

/** The parts of the last heartbeat a window shows as they are. */
const fromAnswer = (answer: HeartbeatAnswer | null) => ({
  serverOffsetMs: answer?.clockOffsetMs ?? 0, settings: answer?.settings ?? null, presence: answer?.presence ?? null, notices: answer?.notices ?? [], unread: answer?.unreadMessages ?? 0,
});
