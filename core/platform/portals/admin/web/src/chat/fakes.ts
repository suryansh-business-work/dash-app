/** Stand-ins for what jsdom lacks in a call: the camera and microphone, and the browser-to-browser connection. */
import { act } from '@testing-library/react';
import { vi } from 'vitest';
import { FakeEventSource } from '../../../../../ui/src/test/eventSource.ts';
import type { Call, Message, Overview, Thread } from './api.ts';

export const ADMIN = '/api/o/acme/admin';
export const CHAT = `${ADMIN}/chat`;

export class FakeTrack {
  enabled = true;
  stopped = false;
  constructor(readonly kind: 'audio' | 'video') {}
  stop() { this.stopped = true; }
}

export class FakeStream {
  constructor(readonly tracks: FakeTrack[]) {}
  getTracks() { return this.tracks; }
}

export class FakePeer {
  static all: FakePeer[] = [];
  onicecandidate: ((e: { candidate: { toJSON: () => unknown } | null }) => void) | null = null;
  ontrack: ((e: { streams: unknown[] }) => void) | null = null;
  added: FakeTrack[] = [];
  remote: unknown[] = [];
  candidates: unknown[] = [];
  local: unknown = null;
  closed = false;
  constructor(readonly config: unknown) { FakePeer.all.push(this); }
  addTrack(t: FakeTrack) { this.added.push(t); }
  async createOffer() { return { type: 'offer', sdp: 'o' }; }
  async createAnswer() { return { type: 'answer', sdp: 'a' }; }
  async setLocalDescription(d: unknown) { this.local = d; }
  async setRemoteDescription(d: unknown) { this.remote.push(d); }
  async addIceCandidate(c: unknown) { this.candidates.push(c); }
  close() { this.closed = true; }
}

/** Puts the fakes in place; `refuse` makes the microphone say no. */
export function stubMedia(refuse = false) {
  FakePeer.all = [];
  const streams: FakeStream[] = [];
  vi.stubGlobal('RTCPeerConnection', FakePeer);
  const getUserMedia = vi.fn(async ({ video }: { video: boolean }) => {
    if (refuse) throw new Error('Permission denied');
    const s = new FakeStream(video ? [new FakeTrack('audio'), new FakeTrack('video')] : [new FakeTrack('audio')]);
    streams.push(s);
    return s;
  });
  Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia }, configurable: true });
  return { streams, getUserMedia };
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
  editedAt: null, deletedAt: null, pinnedAt: null, pinnedBy: null, edits: 0, files: [], ...over,
});

export const overview = (over: Partial<Overview> = {}): Overview => ({
  me: 'owner@acme.com', manages: true,
  people: [
    { email: 'owner@acme.com', name: 'Olga', role: 'owner', online: true },
    { email: 'asha@acme.com', name: 'Asha', role: 'member', online: true },
    { email: 'ravi@acme.com', name: '', role: 'member', online: false },
  ],
  threads: [thread()], ...over,
});

export const call = (over: Partial<Call> = {}): Call => ({
  id: 'k1', thread: 'c-1', by: 'asha@acme.com', video: true, people: ['owner@acme.com', 'asha@acme.com'], joined: ['asha@acme.com'], declined: [],
  status: 'ringing', startedAt: '2026-12-20T10:00:00Z', answeredAt: null, endedAt: null, durationMs: 0, ...over,
});
