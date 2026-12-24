import { afterEach, beforeEach, vi } from 'vitest';

/** Keeps the worker's own log lines out of the test output, and readable by the test. Loaded as a setup file. */
export const logged: string[] = [];

beforeEach(() => {
  logged.length = 0;
  for (const stream of [process.stdout, process.stderr]) {
    vi.spyOn(stream, 'write').mockImplementation((chunk: string | Uint8Array) => {
      logged.push(String(chunk));
      return true;
    });
  }
});

afterEach(() => {
  vi.restoreAllMocks();
});

interface Line {
  level: string;
  operation: string;
  [field: string]: unknown;
}

/** The log entries written so far, parsed. */
export const entries = (): Line[] => logged.filter((line) => line.startsWith('{')).map((line) => JSON.parse(line) as Line);

/** The operations that were logged, in order. */
export const operations = (): string[] => entries().map((entry) => entry.operation);
