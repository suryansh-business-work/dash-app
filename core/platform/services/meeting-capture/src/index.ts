import { mkdir, rm } from 'node:fs/promises';
import path from 'node:path';
import { captureWith } from './audio/capture.js';
import { pulseSinks } from './audio/pulse.js';
import { Notifier } from './callback/notifier.js';
import { readConfig } from './config.js';
import { createApp } from './http/app.js';
import { routesOf } from './http/routes.js';
import { errorName, log } from './log.js';
import { launchChromium } from './meet/chromium.js';
import { SessionManager, freeBytesOf } from './sessions/manager.js';
import { TIMING } from './sessions/timing.js';
import { createEngine, withRetries } from './stt/engine.js';
import { pause } from './util/time.js';

const JANITOR_MS = 60_000;
const HOUR_MS = 60 * 60_000;
const MB = 1024 * 1024;

const config = readConfig(process.env);

// Nothing recorded outlives the process that recorded it: a restart starts clean, and the portal turns what it already
// has into notes.
const sessionsDir = path.join(config.workDir, 'sessions');
await rm(sessionsDir, { recursive: true, force: true });
await mkdir(sessionsDir, { recursive: true });

const manager = new SessionManager({
  maxSessions: config.maxSessions,
  workDir: config.workDir,
  minFreeMb: config.minFreeMb,
  ttlMs: config.sessionTtlHours * HOUR_MS,
  deps: {
    launch: (sink) => launchChromium({ executablePath: config.chromium, sandbox: config.chromiumSandbox, env: process.env }, sink),
    sinks: pulseSinks(config.pactl),
    capture: captureWith(config.ffmpeg),
    engine: withRetries(createEngine(config.speech), config.speech.attempts),
    notifier: new Notifier({ secret: config.secret, attempts: config.callbackAttempts, giveUpMs: config.callbackGiveUpMinutes * 60_000 }),
    now: Date.now,
    sleep: pause,
    timing: TIMING,
    freeBytes: freeBytesOf,
    hardFreeBytes: config.hardFreeMb * MB,
    admissionTimeoutSeconds: config.admissionTimeoutSeconds,
  },
});

const server = createApp(routesOf(manager, { callbackHosts: config.callbackHosts, maxAudioRetentionHours: config.maxAudioRetentionHours }), { secret: config.secret });

const janitor = setInterval(() => {
  manager.sweep().catch((error: unknown) => log.warn('janitor.failed', { name: errorName(error) }));
}, JANITOR_MS);

let stopping = false;
const stop = async (): Promise<void> => {
  if (stopping) return;
  stopping = true;
  log.info('stopping');
  clearInterval(janitor);
  server.close();
  server.closeIdleConnections();
  await manager.shutdown(config.shutdownGraceSeconds * 1000);
  process.exit(0);
};
for (const signal of ['SIGTERM', 'SIGINT'] as const) {
  process.on(signal, () => {
    stop().catch(() => process.exit(1));
  });
}

server.listen(config.port, () =>
  log.info('started', { port: config.port, max_sessions: config.maxSessions, speech: config.speech.engine, callback_hosts: config.callbackHosts.length }),
);
