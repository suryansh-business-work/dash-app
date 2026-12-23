/** The computers and phones the app runs on: how they are called, which one this is, and how the app gets onto them. */
import { msg } from '@dashapp/platform-ui';
import type { Platform, Release, ReleaseFile } from './api.ts';

export const SYSTEMS: Readonly<Record<Platform, string>> = { win32: 'Windows', darwin: 'macOS', linux: 'Linux', android: 'Android', ios: 'iPhone' };
/** The phone systems: the app there records less, because the system lets it see less. */
export const PHONES: ReadonlySet<Platform> = new Set<Platform>(['android', 'ios']);
export const ARCH: Readonly<Record<string, string>> = { x64: msg('64-bit (Intel, AMD)'), arm64: msg('ARM (Apple silicon, Snapdragon)'), universal: msg('Every processor') };

/** Below 0 when `a` is the older version. */
export function versionOrder(a: string, b: string): number {
  const [x, y] = [a, b].map((v) => v.split('-')[0]!.split('.').map(Number));
  return [0, 1, 2].map((i) => (x![i] || 0) - (y![i] || 0)).find((d) => d !== 0) ?? 0;
}

/** The visitor's system; null for systems there is no app for. Phones come first: they name Linux and Mac OS too. */
export function systemOf(userAgent: string): Platform | null {
  if (/android/i.test(userAgent)) return 'android';
  if (/iphone|ipad/i.test(userAgent)) return 'ios';
  if (/windows/i.test(userAgent)) return 'win32';
  if (/mac os|macintosh/i.test(userAgent)) return 'darwin';
  return /linux|x11/i.test(userAgent) ? 'linux' : null;
}

/** The files of the newest version that has some for `platform`. */
export function newestFor(releases: readonly Release[], platform: Platform): { release: Release; files: ReleaseFile[] } | null {
  const release = releases.find((r) => r.files.some((f) => f.platform === platform));
  return release ? { release, files: release.files.filter((f) => f.platform === platform) } : null;
}

type Guide = { needs: string; steps: string[]; permissions: string[] };
export const GUIDES: Readonly<Record<Platform, Guide>> = {
  win32: {
    needs: msg('Windows 10 or newer, 64-bit'),
    steps: [
      msg('Open the downloaded file and follow the installer.'),
      msg('If Windows says it does not know the app yet, check that the file came from this page, then choose “More info” and “Run anyway”.'),
      msg('Start Time Tracker from the Start menu.'),
    ],
    permissions: [msg('The camera, only if your organization adds a camera picture to screenshots.'), msg('Location, only if your organization records places.')],
  },
  darwin: {
    needs: msg('macOS 12 or newer'),
    steps: [
      msg('Open the downloaded file and drag Time Tracker into Applications.'),
      msg('Open it from Applications. If macOS does not let it start, allow it under System Settings, Privacy & Security.'),
      msg('Allow Screen Recording and Accessibility when the app asks, then open it again.'),
    ],
    permissions: [
      msg('Screen Recording, for screenshots. Without it they are empty.'), msg('Accessibility, to know which app is in front and to count keys and clicks.'),
      msg('The camera, only if your organization adds a camera picture to screenshots.'), msg('Location, only if your organization records places.'),
    ],
  },
  linux: {
    needs: msg('A 64-bit desktop of the last years, such as Ubuntu 22.04'),
    steps: [
      msg('Put the downloaded file where it can stay.'),
      msg('Allow it to run as a program: in its properties, or with chmod +x in a terminal.'),
      msg('Open it.'),
    ],
    permissions: [msg('With Wayland your desktop may ask each time before it lets the app take a screenshot, and counting keys and clicks may not work. An Xorg session has neither limit.')],
  },
  android: {
    needs: msg('Android 7 or newer'),
    steps: [
      msg('Open the downloaded file on the phone. If Android asks, allow your browser to install apps.'),
      msg('Open Time Tracker from the app list.'),
    ],
    permissions: [
      msg('Notifications: one stays up while you track, and each screenshot shows one.'),
      msg('Screen capture, asked each time you start, only if your organization takes screenshots. Without it tracking does not start.'),
      msg('The camera, only if your organization adds a camera picture to screenshots.'),
      msg('Phones never count key presses or taps, and the app does not see which other apps you use.'),
    ],
  },
  ios: {
    needs: msg('iOS 15 or newer'),
    steps: [msg('Install the app from the link your organization gives you (App Store or TestFlight).'), msg('Open Time Tracker.')],
    permissions: [
      msg('Nothing. iPhone lets no app see the screen, other apps or the camera in the background, so the app takes no screenshots and counts time only while it is open.'),
    ],
  },
};
