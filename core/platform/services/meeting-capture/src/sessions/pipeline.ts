import { readFile, rm, stat } from 'node:fs/promises';
import { isSilent, listSegments, segmentPath, type SegmentInfo } from '../audio/files.js';
import type { Channel } from '../callback/notifier.js';
import { conflict, notFound } from '../errors.js';
import { errorName, log } from '../log.js';
import type { SpeechEngine, SpokenLine } from '../stt/engine.js';
import { SpeechError } from '../stt/engine.js';

/**
 * From a recorded part to the portal: when a part is complete it is turned into text by the speech engine, told to the
 * portal as a `segment` event, and its audio is deleted at once or kept for the hours the portal asked. Parts are done
 * one after the other, in order, so the times of a part (counted from the start of the recording) are always known.
 */

/** A part shorter than this is only the tail of a stopped recording: it is deleted and never reported. */
export const MIN_PART_SECONDS = 1;
const HOUR_MS = 3_600_000;
const MAX_LINES = 5_000;
const MAX_LINE_CHARS = 2_000;

export interface PipelineOptions {
  session: string;
  dir: string;
  language: string;
  retentionHours: number;
  engine: SpeechEngine;
  channel: Channel;
  now: () => number;
}

interface Part {
  index: number;
  seconds: number;
  startMs: number;
  /** Whether its audio is still on disk. */
  audio: boolean;
  /** When its audio may go, once it is kept for a while. */
  keepUntil: number | null;
}

const exists = (file: string): Promise<boolean> => stat(file).then(() => true, () => false);

export class SegmentPipeline {
  private readonly options: PipelineOptions;
  private readonly parts = new Map<number, Part>();
  private readonly seen = new Set<number>();
  private readonly cancel = new AbortController();
  private work: Promise<void> = Promise.resolve();
  private clockMs = 0;
  private deletedSeconds = 0;

  constructor(options: PipelineOptions) {
    this.options = options;
  }

  /** How many parts will be told to the portal: every complete one that holds more than a tail. */
  get total(): number {
    return this.parts.size;
  }

  /** Looks for parts that are complete now, and starts on them. `stopped`: the recording is over, so all are complete. */
  async scan(stopped: boolean): Promise<void> {
    const found = await listSegments(this.options.dir, stopped);
    for (const info of found) {
      if (info.ready && !this.seen.has(info.index) && !this.cancel.signal.aborted) await this.take(info);
    }
  }

  private async take(info: SegmentInfo): Promise<void> {
    this.seen.add(info.index);
    const seconds = info.seconds;
    if (seconds < MIN_PART_SECONDS) {
      await this.discard(info.index, seconds);
      return;
    }
    const part: Part = { index: info.index, seconds, startMs: this.clockMs, audio: true, keepUntil: null };
    this.clockMs += Math.round(seconds * 1000);
    this.parts.set(info.index, part);
    this.work = this.work.then(() => this.process(part));
  }

  private async discard(index: number, seconds: number): Promise<void> {
    await rm(segmentPath(this.options.dir, index), { force: true });
    this.deletedSeconds += seconds;
  }

  /** Waits until every part taken so far has been told to the portal. */
  async drain(): Promise<void> {
    await this.work;
    await this.options.channel.settled();
  }

  /** Stops work that has not begun and the one in progress; what is on disk is left to the caller. */
  async stop(): Promise<void> {
    this.cancel.abort();
    await this.work;
  }

  /** The length of everything recorded, including what was deleted. */
  async recordedSeconds(stopped: boolean): Promise<number> {
    const files = await listSegments(this.options.dir, stopped);
    return Math.round((files.reduce((sum, file) => sum + file.seconds, this.deletedSeconds)) * 10) / 10;
  }

  private async process(part: Part): Promise<void> {
    const { session, dir, channel, now } = this.options;
    const file = segmentPath(dir, part.index);
    if (this.cancel.signal.aborted) return;
    let lines: SpokenLine[] = [];
    let error = '';
    try {
      const wav = await readFile(file);
      if (!isSilent(wav)) {
        lines = await this.options.engine.transcribe({
          wav,
          language: this.options.language,
          seconds: part.seconds,
          signal: this.cancel.signal,
        });
      }
    } catch (failure) {
      if (this.cancel.signal.aborted) return;
      error = failure instanceof SpeechError ? failure.message : 'The part could not be turned into text';
      log.warn('segment.failed', { session, index: part.index, name: errorName(failure) });
    }
    const kept = await this.settleAudio(part, file);
    const event = {
      event: 'segment' as const,
      session,
      index: part.index,
      startMs: part.startMs,
      seconds: part.seconds,
      audioKept: kept,
      ...(error ? { status: 'failed', error } : {}),
      lines: lines.slice(0, MAX_LINES).map((line) => ({
        startMs: part.startMs + line.startMs,
        endMs: part.startMs + line.endMs,
        speaker: line.speaker,
        text: line.text.slice(0, MAX_LINE_CHARS),
      })),
    };
    log.info('segment.done', { session, index: part.index, lines: event.lines.length, failed: Boolean(error), audioKept: kept });
    await channel.send(event);
  }

  /** Deletes the audio of a part that was handled, unless the portal asked to keep it for a while. */
  private async settleAudio(part: Part, file: string): Promise<boolean> {
    const hours = this.options.retentionHours;
    if (hours > 0 && (await exists(file))) {
      part.keepUntil = this.options.now() + hours * HOUR_MS;
      return true;
    }
    await this.removeFile(part);
    return false;
  }

  private async removeFile(part: Part): Promise<void> {
    if (!part.audio) return;
    part.audio = false;
    part.keepUntil = null;
    await rm(segmentPath(this.options.dir, part.index), { force: true });
    this.deletedSeconds += part.seconds;
  }

  /** Deletes the audio of every part whose time to be kept has passed. */
  async purge(): Promise<number> {
    let removed = 0;
    for (const part of this.parts.values()) {
      if (part.keepUntil !== null && part.keepUntil <= this.options.now()) {
        await this.removeFile(part);
        removed += 1;
      }
    }
    return removed;
  }

  /** The portal asked for the audio of a part to go. A part whose audio is already gone is fine. */
  async deleteAudio(index: number): Promise<void> {
    const part = this.parts.get(index);
    if (!part) {
      // A tail that was dropped, or a part still being written.
      if (this.seen.has(index)) return;
      if (await exists(segmentPath(this.options.dir, index))) throw conflict('NOT_READY', 'This part is still being recorded');
      throw notFound('Part');
    }
    await this.removeFile(part);
  }
}
