import type { Corner, DeviceFacts, Settings } from '../shared/api.ts';
import type { Permission, PermissionKind } from '../shared/state.ts';
import type { Counter } from './record/recorder.ts';
import type { Front } from './record/usage.ts';
import type { Clock } from './record/watch.ts';

/** One screen as it will be sent: scaled, blurred and encoded already. */
export type Picture = { width: number; height: number; bytes: Uint8Array; /** The same picture, small, for lists. */ thumb: Uint8Array; webcam: boolean };
export type Fix = { latitude: number; longitude: number; accuracy: number };

/** Everything the app needs from the computer it runs on. The real one is in `system/`, tests bring their own. */
export type Machine = {
  clock: Clock;
  /** What the server may know about this computer; the app adds its version and its own random id. */
  facts: () => Omit<DeviceFacts, 'machineId' | 'appVersion'>;
  idleMs: () => number;
  locked: () => boolean;
  online: () => boolean;
  counter: Counter;
  front: (titles: boolean) => Promise<Front | null>;
  /** A picture of every screen that is on; with a corner, a photo of the camera goes into the first one. Never fails. */
  pictures: (settings: Settings['screenshots'], corner: Corner | null) => Promise<Picture[]>;
  /** Where the computer is, or null when the system does not say. Never fails. */
  locate: () => Promise<Fix | null>;
  permissions: (settings: Settings) => Permission[];
  openPermission: (kind: PermissionKind) => Promise<void>;
  /** A message of the system; with `sound` it may be heard. */
  notify: (title: string, text: string, sound?: boolean) => void;
  /** Opens an address in the system's browser. Refuses everything that is not on the allow list. */
  openUrl: (url: string) => Promise<void>;
  /** Starts an installer, or shows it where the system cannot start one. */
  openInstaller: (path: string) => Promise<void>;
  setOpenAtLogin: (on: boolean) => void;
  /** Asks where a file should go and writes it there; false when the person did not choose a place. */
  saveFile: (name: string, text: string) => Promise<boolean>;
};
