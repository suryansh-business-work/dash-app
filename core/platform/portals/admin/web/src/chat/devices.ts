/** Which microphone, camera and speaker calls use: chosen by the person, kept in this browser. */

export type Choice = { microphone: string; camera: string; speaker: string };
export type Device = { id: string; label: string };
export type Devices = Record<keyof Choice, Device[]>;

const KEY = 'dashapp.call-devices';
const NONE: Choice = { microphone: '', camera: '', speaker: '' };
const KINDS: Record<keyof Choice, MediaDeviceKind> = { microphone: 'audioinput', camera: 'videoinput', speaker: 'audiooutput' };

/** The choice kept here; empty is the browser's own default. */
export function readChoice(): Choice {
  try {
    return { ...NONE, ...JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<Choice> };
  } catch {
    return NONE;
  }
}

export const keepChoice = (choice: Choice): void => localStorage.setItem(KEY, JSON.stringify(choice));

/** The chosen device when it is there, else any other: an unplugged headset must not stop a call. */
const wanted = (id: string): boolean | MediaTrackConstraints => (id ? { deviceId: { ideal: id } } : true);

export function openMedia({ audio, video }: { audio: boolean; video: boolean }): Promise<MediaStream> {
  const { microphone, camera } = readChoice();
  return navigator.mediaDevices.getUserMedia({ audio: audio && wanted(microphone), video: video && wanted(camera) });
}

/** What is plugged in. Browsers name the devices only once the microphone or camera was allowed. */
export async function listDevices(): Promise<Devices> {
  const all = await navigator.mediaDevices.enumerateDevices();
  const of = (kind: MediaDeviceKind) => all.filter((d) => d.kind === kind && d.deviceId).map((d) => ({ id: d.deviceId, label: d.label }));
  return { microphone: of(KINDS.microphone), camera: of(KINDS.camera), speaker: of(KINDS.speaker) };
}

/** Plays `sound` through the chosen speaker, where the browser lets a page choose one. */
export async function playThrough(sound: HTMLMediaElement, speaker: string): Promise<void> {
  if ('setSinkId' in sound) await sound.setSinkId(speaker);
}

// ---- The connection ----

export type Quality = 'good' | 'fair' | 'poor';
export type Counts = { lost: number; got: number };

/** How a connection is: from the time an answer takes and the part of the sound and picture lost since `before`. */
export function qualityOf(report: Iterable<Record<string, unknown>>, before: Counts): { quality: Quality | null; counts: Counts } {
  let trip: number | null = null;
  const counts = { lost: 0, got: 0 };
  for (const s of report) {
    if (s.type === 'candidate-pair' && s.state === 'succeeded' && typeof s.currentRoundTripTime === 'number') trip = s.currentRoundTripTime;
    if (s.type === 'inbound-rtp') {
      counts.lost += Number(s.packetsLost ?? 0);
      counts.got += Number(s.packetsReceived ?? 0);
    }
  }
  if (trip === null) return { quality: null, counts };
  const lost = Math.max(0, counts.lost - before.lost);
  const part = lost / Math.max(1, lost + counts.got - before.got);
  if (trip < 0.2 && part < 0.03) return { quality: 'good', counts };
  return { quality: trip < 0.4 && part < 0.08 ? 'fair' : 'poor', counts };
}
