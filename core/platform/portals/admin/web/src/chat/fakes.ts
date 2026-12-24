/** Stand-ins for what jsdom lacks in a call: the camera and microphone, and the browser-to-browser connection. */
import { act } from '@testing-library/react';
import { vi } from 'vitest';
import { FakeEventSource } from '../../../../../ui/src/test/eventSource.ts';
import type { Call, CallRecording, Message, Overview, Thread } from './api.ts';

export const ADMIN = '/api/o/acme/admin';
export const CHAT = `${ADMIN}/chat`;

let tracks = 0;
export class FakeTrack {
  id = `track-${tracks += 1}`;
  enabled = true;
  stopped = false;
  onended: (() => void) | null = null;
  constructor(readonly kind: 'audio' | 'video') {}
  stop() { this.stopped = true; }
}

export class FakeStream {
  constructor(readonly tracks: FakeTrack[]) {}
  getTracks() { return this.tracks; }
  addTrack(t: FakeTrack) { this.tracks.push(t); }
  removeTrack(t: FakeTrack) { this.tracks.splice(this.tracks.indexOf(t), 1); }
}

/** One line of a connection for a kind of track: what is sent on it now, and in which streams. */
export class FakeLine {
  direction = 'recvonly';
  streams: unknown[] = [];
  readonly receiver;
  readonly sender;
  constructor(kind: 'audio' | 'video', track: FakeTrack | null) {
    this.receiver = { track: { kind } };
    this.sender = {
      track,
      replaceTrack: async (next: FakeTrack | null) => { this.sender.track = next; },
      setStreams: (...streams: unknown[]) => { this.streams = streams; },
    };
  }
}

export class FakePeer {
  static all: FakePeer[] = [];
  onicecandidate: ((e: { candidate: { toJSON: () => unknown } | null }) => void) | null = null;
  ontrack: ((e: { streams: unknown[] }) => void) | null = null;
  added: FakeTrack[] = [];
  lines: FakeLine[] = [];
  remote: unknown[] = [];
  candidates: unknown[] = [];
  local: unknown = null;
  closed = false;
  stats: Array<Record<string, unknown>> = [];
  constructor(readonly config: unknown) { FakePeer.all.push(this); }
  addTrack(t: FakeTrack) { this.added.push(t); this.lines.push(new FakeLine(t.kind, t)); }
  addTransceiver(kind: 'video') { this.lines.push(new FakeLine(kind, null)); }
  getTransceivers() { return this.lines; }
  /** What the other side sees. */
  get picture() { return this.lines.find((l) => l.receiver.track.kind === 'video')!; }
  async createOffer() { return { type: 'offer', sdp: 'o' }; }
  async createAnswer() { return { type: 'answer', sdp: 'a' }; }
  async setLocalDescription(d: unknown) { this.local = d; }
  async setRemoteDescription(d: { type: string }) {
    this.remote.push(d);
    // An offer always has a line for a picture.
    if (d.type === 'offer' && !this.picture) this.lines.push(new FakeLine('video', null));
  }
  async addIceCandidate(c: unknown) { this.candidates.push(c); }
  async getStats() { return new Map(this.stats.map((s, i) => [String(i), s])); }
  close() { this.closed = true; }
}

/** Puts the fakes in place; `refuse` makes the microphone say no. */
export function stubMedia(refuse = false) {
  FakePeer.all = [];
  const streams: FakeStream[] = [];
  vi.stubGlobal('RTCPeerConnection', FakePeer);
  const getUserMedia = vi.fn(async ({ audio, video }: { audio: unknown; video: unknown }) => {
    if (refuse) throw new Error('Permission denied');
    const s = new FakeStream([...(audio ? [new FakeTrack('audio')] : []), ...(video ? [new FakeTrack('video')] : [])]);
    streams.push(s);
    return s;
  });
  const getDisplayMedia = vi.fn(async () => {
    const s = new FakeStream([new FakeTrack('video')]);
    streams.push(s);
    return s;
  });
  const enumerateDevices = vi.fn(async () => [
    { kind: 'audioinput', deviceId: 'mic-1', label: 'Desk microphone' }, { kind: 'audioinput', deviceId: 'mic-2', label: '' }, { kind: 'videoinput', deviceId: 'cam-1', label: 'Front camera' },
    { kind: 'audiooutput', deviceId: 'out-1', label: 'Headset' }, { kind: 'audiooutput', deviceId: '', label: '' },
  ]);
  Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia, getDisplayMedia, enumerateDevices }, configurable: true });
  return { streams, getUserMedia, getDisplayMedia, enumerateDevices };
}

/** A recorder a test ends by hand; it gives one piece of sound of the type `FakeRecorder.mime`. */
export class FakeRecorder {
  static all: FakeRecorder[] = [];
  static mime = 'audio/webm';
  mimeType = FakeRecorder.mime;
  state = 'inactive';
  ondataavailable: ((e: { data: Blob }) => void) | null = null;
  onstop: (() => void) | null = null;
  constructor(readonly stream: unknown, readonly options?: unknown) { FakeRecorder.all.push(this); }
  start() { this.state = 'recording'; }
  pause() { this.state = 'paused'; }
  resume() { this.state = 'recording'; }
  stop() {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['sound'], { type: this.mimeType }) });
    this.onstop?.();
  }
}

/** Sound in the browser: what is heard is as loud as `FakeSound.sample` (128 is silence). */
export class FakeSound {
  static all: FakeSound[] = [];
  static sample = 192;
  closed = false;
  heard: unknown[] = [];
  tones: Array<{ started: number }> = [];
  currentTime = 0;
  destination = {};
  constructor() { FakeSound.all.push(this); }
  createAnalyser() { return { fftSize: 0, getByteTimeDomainData: (into: Uint8Array) => into.fill(FakeSound.sample) }; }
  createMediaStreamSource(stream: unknown) { this.heard.push(stream); return { connect: () => undefined }; }
  createMediaStreamDestination() { return { stream: new FakeStream([new FakeTrack('audio')]) }; }
  createGain() { return { gain: { value: 1 }, connect: (next: unknown) => next }; }
  createOscillator() {
    const tone = { started: 0, frequency: { value: 0 }, connect: (next: unknown) => next, start: () => { tone.started += 1; }, stop: () => undefined };
    this.tones.push(tone);
    return tone;
  }
  close() { this.closed = true; return Promise.resolve(); }
}

/** Puts the recorder and the sound in place. */
export function stubRecorder(mime = 'audio/webm') {
  FakeRecorder.all = [];
  FakeRecorder.mime = mime;
  FakeSound.all = [];
  FakeSound.sample = 192;
  vi.stubGlobal('MediaRecorder', FakeRecorder);
  vi.stubGlobal('MediaStream', FakeStream);
  vi.stubGlobal('AudioContext', FakeSound);
}

/** Uploads answer with `answers` in turn, each `{ status, body }` (after `wait`); the calls made are given back. */
export function stubUploads(...answers: Array<{ status?: number; body: unknown; wait?: Promise<unknown> }>) {
  const sent: Array<{ url: string; name: string }> = [];
  vi.stubGlobal('XMLHttpRequest', class {
    status = 0;
    responseText = '';
    upload = {};
    url = '';
    onload: (() => void) | null = null;
    open(_method: string, url: string) { this.url = url; }
    setRequestHeader() { /* not needed */ }
    send(form: FormData) {
      const answer = answers[Math.min(sent.length, answers.length - 1)]!;
      sent.push({ url: this.url, name: (form.get('file') as File).name });
      this.status = answer.status ?? 201;
      this.responseText = JSON.stringify(answer.body);
      void Promise.resolve(answer.wait).then(() => setTimeout(() => this.onload?.(), 0));
    }
  });
  return sent;
}

/** Sends a live event on the organization's stream. */
export function tell(event: string, data: unknown) {
  act(() => { FakeEventSource.all.forEach((s) => s.send(event, data)); });
}

export const thread = (over: Partial<Thread> = {}): Thread => ({
  id: 'c-1', kind: 'channel', name: 'sales', topic: 'Deals', private: false, members: ['owner@acme.com', 'asha@acme.com'], with: '',
  joined: true, createdBy: 'owner@acme.com', archived: false, lastAt: '2026-12-20T10:00:00Z', lastText: 'Hello', unread: 0, ...over,
});

export const message = (over: Partial<Message> = {}): Message => ({
  id: 'm1', thread: 'c-1', from: 'asha@acme.com', text: 'Hello', replyTo: null, mentions: [], reactions: [], at: '2026-12-20T10:00:00Z',
  editedAt: null, deletedAt: null, pinnedAt: null, pinnedBy: null, edits: 0, files: [], forwardedFrom: null, place: null, ...over,
});

export const overview = (over: Partial<Overview> = {}): Overview => ({
  me: 'owner@acme.com', manages: true, status: 'available', settings: { enterSends: false, textSize: 'normal', sounds: false },
  people: [
    { email: 'owner@acme.com', name: 'Olga', role: 'owner', online: true, status: 'available' },
    { email: 'asha@acme.com', name: 'Asha', role: 'member', online: true, status: 'available' },
    { email: 'ravi@acme.com', name: '', role: 'member', online: false, status: 'offline' },
  ],
  threads: [thread()], ...over,
});

export const call = (over: Partial<Call & { recordings: CallRecording[] }> = {}): Call & { recordings: CallRecording[] } => ({
  id: 'k1', thread: 'c-1', by: 'asha@acme.com', video: true, people: ['owner@acme.com', 'asha@acme.com'], joined: ['asha@acme.com'], declined: [],
  status: 'ringing', startedAt: '2026-12-20T10:00:00Z', answeredAt: null, endedAt: null, durationMs: 0, sharing: null, recording: null, recordings: [], ...over,
});

export const recording = (over: Partial<CallRecording> = {}): CallRecording => ({
  id: 'r1', call: 'k1', by: 'owner@acme.com', at: '2026-12-20T10:01:00Z', agreed: ['owner@acme.com', 'asha@acme.com'], seconds: 62, peaks: [5, 60], words: 'done', why: '',
  deletedBy: null, deletedAt: null, ...over,
});
