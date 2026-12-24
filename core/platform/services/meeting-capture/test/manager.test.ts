import { access, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { freeBytesOf } from '../src/sessions/manager.js';
import { managerOf, part, snap, spec, tempDir, world } from './helpers/world.js';
import { operations } from './helpers/quiet.js';

const HOUR = 3_600_000;

describe('slots and disk', () => {
  it('starts a session in its own folder, and answers the same one to the same request', async () => {
    const w = await world();
    w.hold = true;
    w.page.look = () => snap('in');
    const manager = managerOf(w);
    const first = await manager.create(spec());
    expect(first.created).toBe(true);
    expect(first.session.dir).toBe(path.join(w.dir, 'sessions', 'm1-1'));
    await access(first.session.dir);
    const again = await manager.create(spec());
    expect(again).toEqual({ session: first.session, created: false });
    expect(manager.count).toBe(1);
    await manager.shutdown(1000);
  });

  it('refuses a session when all slots are used, but counts only sessions that are still going', async () => {
    const w = await world();
    w.hold = true;
    w.page.look = () => snap('in');
    const manager = managerOf(w, { maxSessions: 2 });
    await manager.create(spec({ id: 'a-1' }));
    await manager.create(spec({ id: 'b-1' }));
    await expect(manager.create(spec({ id: 'c-1' }))).rejects.toMatchObject({ code: 'AT_CAPACITY', status: 429 });
    expect(manager.active).toBe(2);
    await manager.leave('a-1');
    expect(manager.active).toBe(1);
    await manager.create(spec({ id: 'c-1' }));
    expect(manager.count).toBe(3);
    await manager.shutdown(1000);
  });

  it('refuses a session when the disk is below the floor, and one that clashes by id', async () => {
    const w = await world();
    const manager = managerOf(w, { minFreeMb: 2048 });
    w.free = 2048 * 1024 * 1024 - 1;
    await expect(manager.create(spec())).rejects.toMatchObject({ code: 'DISK_FULL', status: 507 });
    w.free = 2048 * 1024 * 1024;
    w.hold = true;
    w.page.look = () => snap('in');
    await manager.create(spec());
    await expect(manager.create(spec({ meetingUrl: 'https://meet.google.com/aaa-bbbb-ccc' }))).rejects.toMatchObject({ code: 'DUPLICATE', status: 409 });
    await expect(manager.create(spec({ org: 'other' }))).rejects.toMatchObject({ code: 'DUPLICATE' });
    await manager.shutdown(1000);
  });

  it('lets only one of two requests that arrive together take the last slot', async () => {
    const w = await world();
    w.hold = true;
    w.page.look = () => snap('in');
    const manager = managerOf(w, { maxSessions: 1 });
    const results = await Promise.allSettled([manager.create(spec({ id: 'a-1' })), manager.create(spec({ id: 'b-1' }))]);
    expect(results.map((r) => r.status).sort()).toEqual(['fulfilled', 'rejected']);
    await manager.shutdown(1000);
  });

  it('starts one session when the same request arrives twice together', async () => {
    const w = await world();
    w.hold = true;
    w.page.look = () => snap('in');
    const manager = managerOf(w, { maxSessions: 2 });
    const both = await Promise.all([manager.create(spec()), manager.create(spec())]);
    expect(both.map((r) => r.created).sort()).toEqual([false, true]);
    expect(both[0]?.session).toBe(both[1]?.session);
    expect(w.callbacks).toHaveLength(1);
    await manager.shutdown(1000);
  });

  it('does not keep a session whose folder cannot be made', async () => {
    const w = await world();
    const file = path.join(w.dir, 'a-file');
    await writeFile(file, 'x');
    const manager = managerOf(w, { workDir: file });
    await expect(manager.create(spec())).rejects.toThrow();
    expect(manager.count).toBe(0);
  });

  it('knows the free disk of a folder', async () => {
    expect(await freeBytesOf(await tempDir())).toBeGreaterThan(0);
  });
});

describe('looking at and ending sessions', () => {
  it('says 404 for a session it does not know, and removes one with its files', async () => {
    const w = await world();
    w.hold = true;
    w.page.look = () => snap('in');
    const manager = managerOf(w);
    expect(() => manager.get('none-1')).toThrow('Session not found');
    await expect(manager.view('none-1')).rejects.toMatchObject({ status: 404 });
    const { session } = await manager.create(spec());
    await part(session.dir, 0, 2);
    expect((await manager.view('m1-1')).state).toBe('IN_MEETING');
    await manager.remove('m1-1');
    await expect(access(session.dir)).rejects.toThrow();
    expect(manager.count).toBe(0);
    expect(w.sinks.removed).toEqual(['7']);
    await expect(manager.remove('m1-1')).rejects.toMatchObject({ code: 'NOT_FOUND' });
  });
});

describe('the janitor', () => {
  it('deletes audio kept past its hours, asks again for events not taken, and drops sessions nobody collected', async () => {
    const w = await world();
    w.hold = true;
    w.page.look = () => snap('in');
    const manager = managerOf(w, { ttlMs: 6 * HOUR });
    const { session } = await manager.create(spec({ audioRetentionHours: 2 }));
    await part(session.dir, 0, 2);
    await session.leave();
    await session.flush();

    await manager.sweep(w.clock.t + 1 * HOUR);
    expect(manager.count).toBe(1);
    expect(w.channel.retried).toBe(1);
    await access(path.join(session.dir, 'seg0000.wav'));

    w.clock.t += 2 * HOUR;
    await manager.sweep(w.clock.t);
    await expect(access(path.join(session.dir, 'seg0000.wav'))).rejects.toThrow();
    expect(manager.count).toBe(1);

    await manager.sweep(w.clock.t + 6 * HOUR + 1);
    expect(manager.count).toBe(0);
    await expect(access(session.dir)).rejects.toThrow();
  });

  it('keeps a finished session as long as the audio it may still hold', async () => {
    const w = await world();
    w.page.look = () => snap('ended');
    const manager = managerOf(w, { ttlMs: HOUR });
    const { session } = await manager.create(spec({ audioRetentionHours: 10 }));
    await session.done;
    await manager.sweep(w.clock.t + 5 * HOUR);
    expect(manager.count).toBe(1);
    await manager.sweep(w.clock.t + 10 * HOUR + 1);
    expect(manager.count).toBe(0);
  });

  it('does not drop a session that is still going, and survives one that fails its housekeeping', async () => {
    const w = await world();
    w.hold = true;
    w.page.look = () => snap('in');
    const manager = managerOf(w, { ttlMs: HOUR });
    const { session } = await manager.create(spec());
    session.housekeeping = async () => {
      throw new Error('disk gone');
    };
    await manager.sweep(w.clock.t + 100 * HOUR);
    expect(manager.count).toBe(1);
    expect(operations()).toContain('janitor.session_failed');
    await manager.shutdown(1000);
  });
});

describe('shutting down', () => {
  it('leaves every call, lets what is recorded reach the portal, and then refuses new sessions with a wait', async () => {
    const w = await world();
    w.hold = true;
    w.page.look = () => snap('in');
    const manager = managerOf(w, { maxSessions: 2 });
    const { session } = await manager.create(spec());
    await part(session.dir, 0, 2);
    await part(session.dir, 1, 2);
    await manager.shutdown(5_000);
    expect(session.state).toBe('LEFT');
    expect(w.channel.sent.filter((e) => e.event === 'segment')).toHaveLength(2);
    await expect(manager.create(spec({ id: 'z-1' }))).rejects.toMatchObject({ code: 'AT_CAPACITY', status: 503 });
  });

  it('stops waiting for the portal when the grace is over', async () => {
    const w = await world();
    w.hold = true;
    w.page.look = () => snap('in');
    const manager = managerOf(w);
    const { session } = await manager.create(spec());
    session.flush = () => new Promise(() => undefined);
    const began = Date.now();
    await manager.shutdown(40);
    expect(Date.now() - began).toBeLessThan(2_000);
    expect(session.state).toBe('LEFT');
  });
});
