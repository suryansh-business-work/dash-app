import { mkdir, rm, statfs } from 'node:fs/promises';
import path from 'node:path';
import { WorkerError, conflict, notFound } from '../errors.js';
import { errorName, log } from '../log.js';
import { MeetingSession, type SessionDeps, type SessionView } from './session.js';
import type { SessionSpec } from './spec.js';

/**
 * Every session on this worker, and the limits that keep them from taking the machine: a slot count, a disk floor,
 * and a janitor that deletes audio kept past its hours and sessions nobody collected.
 */

export interface ManagerOptions {
  maxSessions: number;
  workDir: string;
  minFreeMb: number;
  ttlMs: number;
  deps: SessionDeps;
}

const MB = 1024 * 1024;
const HOUR_MS = 3_600_000;

export async function freeBytesOf(dir: string): Promise<number> {
  const disk = await statfs(dir);
  return disk.bavail * disk.bsize;
}

export class SessionManager {
  private readonly options: ManagerOptions;
  private readonly sessions = new Map<string, MeetingSession>();
  private draining = false;

  constructor(options: ManagerOptions) {
    this.options = options;
  }

  /** Sessions still joining or in a call; finished ones waiting to be collected do not count. */
  get active(): number {
    return [...this.sessions.values()].filter((session) => !session.finished).length;
  }

  get max(): number {
    return this.options.maxSessions;
  }

  get count(): number {
    return this.sessions.size;
  }

  /**
   * Starts a session. The same request again (same id, organization and meeting) answers the session it started, so a
   * portal that did not hear the first answer is not told "duplicate"; the same id for anything else is a conflict.
   */
  async create(spec: SessionSpec): Promise<{ session: MeetingSession; created: boolean }> {
    const known = this.sessions.get(spec.id);
    if (known) return { session: this.same(known, spec), created: false };
    // The portal waits and asks again on this code, which is what it should do while the worker restarts.
    if (this.draining) throw new WorkerError('AT_CAPACITY', 'The worker is shutting down', 503);
    if (this.active >= this.options.maxSessions) throw new WorkerError('AT_CAPACITY', 'Every note taker slot on this worker is in use', 429);
    const free = await this.options.deps.freeBytes(this.options.workDir);
    if (free < this.options.minFreeMb * MB) throw new WorkerError('DISK_FULL', 'The worker does not have enough free disk to record', 507);
    // Checked again after the only wait, so two requests at once cannot both pass.
    const raced = this.sessions.get(spec.id);
    if (raced) return { session: this.same(raced, spec), created: false };
    if (this.active >= this.options.maxSessions) throw new WorkerError('AT_CAPACITY', 'Every note taker slot on this worker is in use', 429);
    const session = new MeetingSession(spec, path.join(this.options.workDir, 'sessions', spec.id), this.options.deps);
    this.sessions.set(spec.id, session);
    try {
      await mkdir(session.dir, { recursive: true });
    } catch (error) {
      this.sessions.delete(spec.id);
      throw error;
    }
    session.start();
    log.info('session.created', { session: spec.id, org: spec.org });
    return { session, created: true };
  }

  private same(session: MeetingSession, spec: SessionSpec): MeetingSession {
    if (session.spec.org !== spec.org || session.spec.meetingUrl !== spec.meetingUrl) throw conflict('DUPLICATE', 'A session with this id already exists');
    return session;
  }

  get(id: string): MeetingSession {
    const session = this.sessions.get(id);
    if (!session) throw notFound('Session');
    return session;
  }

  async view(id: string): Promise<SessionView> {
    return this.get(id).view();
  }

  async leave(id: string): Promise<MeetingSession> {
    const session = this.get(id);
    await session.leave();
    return session;
  }

  /** Leaves if needed, then drops the session and every file it recorded. */
  async remove(id: string): Promise<void> {
    const session = this.get(id);
    await session.close();
    this.sessions.delete(id);
    await rm(session.dir, { recursive: true, force: true });
    log.info('session.removed', { session: id });
  }

  /** Deletes audio kept past its hours, asks the portal again for events it did not take, and drops old sessions. */
  async sweep(now: number = this.options.deps.now()): Promise<void> {
    for (const session of [...this.sessions.values()]) {
      await session.housekeeping().catch((error: unknown) => log.warn('janitor.session_failed', { session: session.id, name: errorName(error) }));
      const ended = session.endedAt;
      const keep = Math.max(this.options.ttlMs, session.spec.audioRetentionHours * HOUR_MS);
      if (ended !== null && now - ended > keep) await this.remove(session.id);
    }
  }

  /**
   * Leaves every call and lets what is recorded reach the portal, for at most `graceMs`; what is not done by then is
   * dropped (the portal turns what it has into notes).
   */
  async shutdown(graceMs: number): Promise<void> {
    this.draining = true;
    const all = [...this.sessions.values()];
    const deadline = new Promise<void>((resolve) => {
      setTimeout(resolve, graceMs).unref();
    });
    await Promise.race([Promise.all(all.map((session) => session.leave().then(() => session.flush()))), deadline]);
    await Promise.all(all.map((session) => session.close()));
  }
}
