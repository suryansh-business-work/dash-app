import { spawn as nodeSpawn } from 'node:child_process';
import { WorkerError } from '../errors.js';

export type Spawn = typeof nodeSpawn;

/**
 * Runs a tool to its end and returns what it printed. Arguments are an array handed to the process directly: no shell,
 * so no value can become a command.
 */
export function runTool(binary: string, args: readonly string[], timeoutMs: number, spawn: Spawn = nodeSpawn): Promise<string> {
  return new Promise((resolve, reject) => {
    const child = spawn(binary, args, { stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '';
    let err = '';
    const timer = setTimeout(() => child.kill('SIGKILL'), timeoutMs);
    child.stdout.on('data', (chunk: Buffer) => {
      out += chunk.toString();
    });
    child.stderr.on('data', (chunk: Buffer) => {
      err = (err + chunk.toString()).slice(-1_000);
    });
    child.once('error', () => {
      clearTimeout(timer);
      reject(new WorkerError('TOOL_MISSING', `${binary} could not start`, 500));
    });
    child.once('close', (code) => {
      clearTimeout(timer);
      if (code === 0) resolve(out);
      else reject(new WorkerError('TOOL_FAILED', `${binary} exited with ${code}: ${err.slice(0, 200)}`, 500));
    });
  });
}
