import { monitorOf, type Sink, type Sinks } from '../audio/pulse.js';
import type { Capture, StartCapture } from '../audio/capture.js';
import type { Channel, CallbackEvent, Notifier } from '../callback/notifier.js';
import { FAILURE_MESSAGES, MeetFailure } from '../errors.js';
import { errorName, log, safeUrl } from '../log.js';
import { classifyPage, type PageState } from '../meet/classify.js';
import type { LaunchMeetBrowser, MeetBrowser, MeetPage } from '../meet/driver.js';
import type { SpeechEngine } from '../stt/engine.js';
import { abortable, withTimeout } from '../util/time.js';
import { SegmentPipeline } from './pipeline.js';
import type { SessionSpec } from './spec.js';
import type { Timing } from './timing.js';

/**
 * One note taker in one call: LAUNCHING, JOINING, WAITING_ADMISSION, IN_MEETING, then LEFT, or FAILED with a reason
 * code. Audio is recorded only after a person in the call let the note taker in. Every change of state is told to the
 * portal, and so is each recorded part once it has been turned into text.
 */

export type SessionState = 'LAUNCHING' | 'JOINING' | 'WAITING_ADMISSION' | 'IN_MEETING' | 'LEFT' | 'FAILED';
export type LeaveCode = 'LEAVE_REQUESTED' | 'MAX_MINUTES' | 'ALONE' | 'MEETING_ENDED' | 'REMOVED';

const LEAVE_MESSAGES: Readonly<Record<LeaveCode, string>> = {
  LEAVE_REQUESTED: 'The note taker was asked to leave',
  MAX_MINUTES: 'The note taker reached its time limit',
  ALONE: 'Everyone else left the call',
  MEETING_ENDED: 'The meeting ended',
  REMOVED: FAILURE_MESSAGES.REMOVED,
};

export interface SessionDeps {
  launch: LaunchMeetBrowser;
  sinks: Sinks;
  capture: StartCapture;
  engine: SpeechEngine;
  notifier: Pick<Notifier, 'channel'>;
  now: () => number;
  /** Waits, and returns early once the signal fires. */
  sleep: (ms: number, signal: AbortSignal) => Promise<void>;
  timing: Timing;
  /** Bytes free where recordings are written. */
  freeBytes: (dir: string) => Promise<number>;
  /** A call stops, keeping what it has, below this many free bytes. */
  hardFreeBytes: number;
  admissionTimeoutSeconds: number;
}

/** Where a session stands, as the portal reads it (`GET /sessions/{id}`). */
export interface SessionView {
  state: SessionState;
  reasonCode: string | null;
  reason: string | null;
  participants: number | null;
  startedAt: string;
  admittedAt: string | null;
  endedAt: string | null;
  recordedSeconds: number;
  segmentsTotal: number;
}

interface Outcome {
  state: 'LEFT' | 'FAILED';
  code: string;
  message: string;
}

interface JoinAttempt {
  startedAt: number;
  askedAt: number | null;
  lastAskAt: number | null;
  asks: number;
}

interface Watch {
  aloneSince: number | null;
  lostSince: number | null;
}

const left = (code: LeaveCode): Outcome => ({ state: 'LEFT', code, message: LEAVE_MESSAGES[code] });
const iso = (ms: number | null): string | null => (ms === null ? null : new Date(ms).toISOString());
const timedOut = (): Error => Object.assign(new Error('Timed out'), { name: 'TimeoutError' });
const leaving = (): Error => Object.assign(new Error('Leaving'), { name: 'LeavingError' });

export class MeetingSession {
  readonly spec: SessionSpec;
  readonly dir: string;
  readonly startedAt: number;
  private readonly deps: SessionDeps;
  private readonly channel: Channel;
  private readonly pipeline: SegmentPipeline;
  private current: SessionState = 'LAUNCHING';
  private reasonCode: string | null = null;
  private reason: string | null = null;
  private participants: number | null = null;
  private admittedAt: number | null = null;
  private endedAtMs: number | null = null;
  private rejoins = 0;
  private leaveRequested = false;
  private readonly stopper = new AbortController();
  private sinkName = '';
  private sink: Sink | null = null;
  private browser: MeetBrowser | null = null;
  private page: MeetPage | null = null;
  private capture: Capture | null = null;
  private running: Promise<void> | null = null;
  private telling: Promise<void> = Promise.resolve();

  constructor(spec: SessionSpec, dir: string, deps: SessionDeps) {
    this.spec = spec;
    this.dir = dir;
    this.deps = deps;
    this.startedAt = deps.now();
    this.channel = deps.notifier.channel(spec.callback);
    this.pipeline = new SegmentPipeline({
      session: spec.id,
      dir,
      language: spec.language,
      retentionHours: spec.audioRetentionHours,
      engine: deps.engine,
      channel: this.channel,
      now: deps.now,
    });
  }

  get id(): string {
    return this.spec.id;
  }

  get state(): SessionState {
    return this.current;
  }

  get endedAt(): number | null {
    return this.endedAtMs;
  }

  get finished(): boolean {
    return this.current === 'LEFT' || this.current === 'FAILED';
  }

  /** Resolves once the session ended and everything it held is released. Never rejects. */
  get done(): Promise<void> {
    return this.running ?? Promise.resolve();
  }

  start(): void {
    this.running ??= this.run();
  }

  /** Leaves the call (or stops joining it) and waits until the last part is written. */
  async leave(): Promise<void> {
    this.leaveRequested = true;
    this.stopper.abort();
    await this.done;
  }

  /** Leaves, and drops what is still being turned into text. Nothing more is told to the portal. */
  async close(): Promise<void> {
    await this.leave();
    await this.pipeline.stop();
  }

  /** Waits until every recorded part and every event has gone to the portal (or been put away for later). */
  async flush(): Promise<void> {
    await this.pipeline.drain();
    await this.telling;
    await this.channel.settled();
  }

  /** Deletes audio kept past its hours, and asks the portal again for events it did not take. */
  async housekeeping(): Promise<void> {
    await this.pipeline.purge();
    await this.channel.retryLater();
  }

  /** The audio of one part is deleted (the portal stored the words, or its hours passed). */
  deleteSegment(index: number): Promise<void> {
    return this.pipeline.deleteAudio(index);
  }

  private async run(): Promise<void> {
    let outcome: Outcome;
    try {
      outcome = await this.attend();
    } catch (error) {
      outcome = this.failureOf(error);
    }
    await this.cleanUp();
    await this.pipeline.scan(true).catch((error: unknown) => log.warn('session.scan_failed', { session: this.id, name: errorName(error) }));
    this.current = outcome.state;
    this.reasonCode = outcome.code;
    this.reason = outcome.message;
    this.endedAtMs = this.deps.now();
    this.announce();
    log.info('session.end', { session: this.id, state: outcome.state, code: outcome.code, parts: this.pipeline.total });
  }

  private failureOf(error: unknown): Outcome {
    if (error instanceof MeetFailure) return { state: 'FAILED', code: error.code, message: error.message };
    log.warn('session.error', { session: this.id, name: errorName(error) });
    return { state: 'FAILED', code: 'INTERNAL', message: FAILURE_MESSAGES.INTERNAL };
  }

  /** Tells the portal where the session stands now, after the events before it. */
  private announce(): void {
    const state = this.current;
    const snapshot = { reasonCode: this.reasonCode, reason: this.reason, participants: this.participants, admittedAt: iso(this.admittedAt), endedAt: iso(this.endedAtMs) };
    const finished = this.finished;
    this.telling = this.telling.then(async () => {
      const event: CallbackEvent = {
        event: 'status',
        session: this.id,
        state,
        ...snapshot,
        recordedSeconds: await this.pipeline.recordedSeconds(finished),
        segmentsTotal: this.pipeline.total,
      };
      // Not awaited: a portal that is slow to answer must not hold up the call or the next event.
      void this.channel.send(event);
    });
  }

  private async attend(): Promise<Outcome> {
    log.info('session.start', { session: this.id, meeting: safeUrl(this.spec.meetingUrl) });
    this.sink = await this.deps.sinks.create(this.id);
    this.sinkName = this.sink.name;
    const page = await this.join();
    if (!page) return left('LEAVE_REQUESTED');
    this.admittedAt = this.deps.now();
    this.move('IN_MEETING');
    log.info('session.admitted', { session: this.id });
    const capture = this.deps.capture(monitorOf(this.sink), this.dir, this.spec.segmentSeconds);
    this.capture = capture;
    await this.postConsent(page);
    return left(await this.stay(page, capture));
  }

  private move(state: SessionState): void {
    if (this.current === state) return;
    this.current = state;
    this.announce();
  }

  /** Before admission the state shows the step; a rejoin later keeps saying IN_MEETING. */
  private setPhase(state: SessionState): void {
    if (this.admittedAt === null) this.move(state);
  }

  private async openBrowser(): Promise<MeetPage> {
    const { timing } = this.deps;
    this.setPhase('LAUNCHING');
    const launching = this.deps.launch(this.sinkName);
    // A browser that starts after the deadline, or after a leave, must not outlive it.
    const closeLate = (): void => void launching.then((late) => late.close()).catch(() => undefined);
    const wait = withTimeout(launching, timing.launchMs, () => new MeetFailure('INTERNAL', 'The browser did not start in time'));
    const browser = await abortable(wait, this.stopper.signal, leaving).catch((error: unknown) => {
      closeLate();
      throw error;
    });
    this.browser = browser;
    const opening = withTimeout(browser.open(this.spec.meetingUrl), timing.launchMs, () => new MeetFailure('INTERNAL', 'Google Meet did not open in time'));
    const page = await abortable(opening, this.stopper.signal, leaving);
    this.page = page;
    this.setPhase('JOINING');
    return page;
  }

  /** The admitted page, or null when asked to leave first. */
  private async join(): Promise<MeetPage | null> {
    let page: MeetPage;
    try {
      page = await this.openBrowser();
    } catch (error) {
      if (this.leaveRequested) return null;
      throw error;
    }
    const attempt: JoinAttempt = { startedAt: this.deps.now(), askedAt: null, lastAskAt: null, asks: 0 };
    while (!this.leaveRequested) {
      if (page.gone) throw new MeetFailure('BROWSER_CRASHED');
      const view = classifyPage(await page.snapshot());
      if (view.kind === 'IN_MEETING') return page;
      await this.onJoinView(view, page, attempt);
      this.checkJoinDeadline(attempt);
      if (this.capture) await this.pipeline.scan(false);
      await this.deps.sleep(this.deps.timing.joinPollMs, this.stopper.signal);
    }
    return null;
  }

  private async onJoinView(view: PageState, page: MeetPage, attempt: JoinAttempt): Promise<void> {
    switch (view.kind) {
      case 'FAILED':
        throw new MeetFailure(view.code);
      case 'ENDED':
        throw new MeetFailure(view.removed ? 'REMOVED' : 'MEETING_ENDED');
      case 'WAITING':
        this.setPhase('WAITING_ADMISSION');
        attempt.askedAt ??= this.deps.now();
        return;
      case 'PRE_JOIN':
        await this.askToJoin(page, attempt);
        return;
      default:
    }
  }

  private async askToJoin(page: MeetPage, attempt: JoinAttempt): Promise<void> {
    const { timing } = this.deps;
    const now = this.deps.now();
    if (attempt.lastAskAt !== null && now - attempt.lastAskAt < timing.askRetryMs) return;
    if (attempt.asks >= timing.maxAsks) throw new MeetFailure('INTERNAL', 'Google Meet did not take the request to join');
    attempt.asks += 1;
    attempt.lastAskAt = now;
    await page.prepare();
    const asked = await page.askToJoin(this.spec.displayName).catch((error: unknown) => {
      log.warn('session.ask_failed', { session: this.id, name: errorName(error) });
      return false;
    });
    if (asked) attempt.askedAt ??= now;
  }

  private checkJoinDeadline(attempt: JoinAttempt): void {
    const now = this.deps.now();
    if (attempt.askedAt !== null) {
      if (now - attempt.askedAt >= this.deps.admissionTimeoutSeconds * 1000) throw new MeetFailure('ADMISSION_TIMEOUT');
      return;
    }
    if (now - attempt.startedAt >= this.deps.timing.joinScreenMs) throw new MeetFailure('INTERNAL', 'Google Meet did not show its join screen in time');
  }

  /** Best effort: a consent message that cannot be posted is logged, and the call goes on. */
  private async postConsent(page: MeetPage): Promise<void> {
    const message = this.spec.consentMessage;
    if (!message) return;
    const posted = await withTimeout(page.sendChat(message), this.deps.timing.stepMs, timedOut).catch((error: unknown) => {
      log.warn('consent.failed', { session: this.id, name: errorName(error) });
      return false;
    });
    if (posted) log.info('consent.posted', { session: this.id });
    else log.warn('consent.not_posted', { session: this.id });
  }

  private async stay(admitted: MeetPage, capture: Capture): Promise<LeaveCode> {
    const watch: Watch = { aloneSince: null, lostSince: null };
    let page = admitted;
    for (;;) {
      const ending = this.endingReason();
      if (ending) return ending;
      if (!capture.running) throw new MeetFailure('CAPTURE_FAILED');
      if ((await this.deps.freeBytes(this.dir)) < this.deps.hardFreeBytes) throw new MeetFailure('DISK_FULL');
      await this.pipeline.scan(false);
      if (page.gone || this.lostTooLong(watch)) {
        page = await this.rejoin(page);
        watch.lostSince = null;
        continue;
      }
      const code = this.read(classifyPage(await page.snapshot()), watch);
      if (code) return code;
      await this.deps.sleep(this.deps.timing.meetingPollMs, this.stopper.signal);
    }
  }

  private endingReason(): LeaveCode | null {
    if (this.leaveRequested) return 'LEAVE_REQUESTED';
    const inCall = this.deps.now() - Number(this.admittedAt);
    return inCall >= this.spec.maxMinutes * 60_000 ? 'MAX_MINUTES' : null;
  }

  private lostTooLong(watch: Watch): boolean {
    return watch.lostSince !== null && this.deps.now() - watch.lostSince >= this.deps.timing.lostGraceMs;
  }

  private read(view: PageState, watch: Watch): LeaveCode | null {
    const now = this.deps.now();
    if (view.kind === 'ENDED') return view.removed ? 'REMOVED' : 'MEETING_ENDED';
    if (view.kind !== 'IN_MEETING') {
      watch.lostSince ??= now;
      return null;
    }
    watch.lostSince = null;
    this.participants = view.participants;
    if (view.participants === null || view.participants > 0) {
      watch.aloneSince = null;
      return null;
    }
    watch.aloneSince ??= now;
    return now - watch.aloneSince >= this.spec.aloneMinutes * 60_000 ? 'ALONE' : null;
  }

  /** A new browser into the same call; the recording keeps running meanwhile. */
  private async rejoin(stale: MeetPage): Promise<MeetPage> {
    while (this.rejoins < this.deps.timing.rejoinAttempts) {
      this.rejoins += 1;
      log.warn('session.rejoin', { session: this.id, attempt: this.rejoins });
      await this.closeBrowser();
      try {
        return (await this.join()) ?? stale;
      } catch (error) {
        log.warn('session.rejoin_failed', { session: this.id, name: errorName(error) });
      }
    }
    throw new MeetFailure('BROWSER_CRASHED');
  }

  private async settle(work: Promise<unknown>, operation: string): Promise<void> {
    await withTimeout(work, this.deps.timing.stepMs, timedOut).catch((error: unknown) => {
      log.warn(operation, { session: this.id, name: errorName(error) });
    });
  }

  private async closeBrowser(): Promise<void> {
    const browser = this.browser;
    this.browser = null;
    this.page = null;
    if (browser) await this.settle(browser.close(), 'session.browser_close_failed');
  }

  private async cleanUp(): Promise<void> {
    const page = this.page;
    if (this.admittedAt !== null && page && !page.gone) await this.settle(page.leave(), 'session.leave_failed');
    if (this.capture) await this.capture.stop();
    await this.closeBrowser();
    if (this.sink) await this.settle(this.deps.sinks.remove(this.sink), 'session.sink_remove_failed');
  }

  private recordingStopped(): boolean {
    return !this.capture?.running;
  }

  async view(): Promise<SessionView> {
    return {
      state: this.current,
      reasonCode: this.reasonCode,
      reason: this.reason,
      participants: this.participants,
      startedAt: new Date(this.startedAt).toISOString(),
      admittedAt: iso(this.admittedAt),
      endedAt: iso(this.endedAtMs),
      recordedSeconds: await this.pipeline.recordedSeconds(this.recordingStopped()),
      segmentsTotal: this.pipeline.total,
    };
  }
}
