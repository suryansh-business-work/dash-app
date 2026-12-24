import { EventEmitter } from 'node:events';
import { PassThrough } from 'node:stream';
import { vi } from 'vitest';
import type { Spawn } from '../../src/util/run.js';

/** A child process that does nothing until a test says how it went. */
export class FakeProcess extends EventEmitter {
  readonly stdout = new PassThrough();
  readonly stderr = new PassThrough();
  readonly kill = vi.fn((_signal?: string) => true);

  /** Says what it has to say, then ends. */
  async end(code: number | null, out = '', err = ''): Promise<void> {
    this.stdout.write(out);
    this.stderr.write(err);
    await new Promise((resolve) => {
      setImmediate(resolve);
    });
    this.emit('close', code);
  }
}

export interface FakeSpawn {
  spawn: Spawn;
  /** Each start, as [binary, arguments, options]. */
  starts: () => unknown[][];
  latest: () => FakeProcess;
}

export function fakeSpawn(): FakeSpawn {
  const processes: FakeProcess[] = [];
  const spawn = vi.fn((..._args: unknown[]) => {
    const made = new FakeProcess();
    processes.push(made);
    return made;
  });
  return {
    spawn: spawn as unknown as Spawn,
    starts: () => spawn.mock.calls,
    latest: () => {
      const last = processes.at(-1);
      if (!last) throw new Error('Nothing was started');
      return last;
    },
  };
}
