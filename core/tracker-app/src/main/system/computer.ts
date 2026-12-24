import { app, dialog, net, Notification, powerMonitor, screen, shell } from 'electron';
import { writeFile } from 'node:fs/promises';
import os from 'node:os';
import { join } from 'node:path';
import { performance } from 'node:perf_hooks';
import type { Platform } from '../../shared/api.ts';
import { isMap, isOurs } from '../../shared/links.ts';
import type { Machine } from '../machine.ts';
import type { Log } from '../store/log.ts';
import { setOpenAtLogin } from './autostart.ts';
import { inputCounter } from './counter.ts';
import { frontReader, nativeFiles } from './front.ts';
import type { Helper } from './helper.ts';
import { openPermission, permissionsOf } from './permissions.ts';
import { pictureTaker } from './pictures.ts';
import { run } from './run.ts';
import { windowsPlace } from './windowsPlace.ts';

export type ComputerOptions = { platform: Platform; log: Log; helper: Helper; /** A press on a message of the system opens the window. */ onClick: () => void };

const ADDRESS = /^mailto:[\w.+-]+@[\w.-]+$/;

/** A development run may also open the pages of a server on this computer. */
const isLocal = (url: string) => !app.isPackaged && URL.canParse(url) && new URL(url).hostname === 'localhost';

/** The computer the app runs on. */
export function computer({ platform, log, helper, onClick }: ComputerOptions): Machine {
  /** Messages on the screen: without this they could be thrown away before they are pressed. */
  const messages = new Set<Notification>();
  return {
    clock: {
      now: Date.now,
      // Goes on while the computer sleeps: on Windows and macOS this clock does, on Linux only the uptime.
      mono: platform === 'linux' ? () => os.uptime() * 1000 : () => performance.now(),
    },
    facts: () => facts(platform),
    idleMs: () => powerMonitor.getSystemIdleTime() * 1000,
    locked: () => powerMonitor.getSystemIdleState(60) === 'locked',
    online: () => net.isOnline(),
    counter: inputCounter(log),
    front: frontReader(platform, nativeFiles(app.isPackaged, process.resourcesPath, app.getAppPath()), run, log),
    pictures: pictureTaker(() => helper.photo(), log),
    locate: () => (platform === 'win32' ? windowsPlace(run, log) : helper.place()),
    permissions: (settings) => permissionsOf(platform, settings, process.env['XDG_SESSION_TYPE']),
    openPermission: (kind) => openPermission(platform, kind),
    notify: (title, body, sound = false) => {
      if (!Notification.isSupported()) return;
      const message = new Notification({ title, body, silent: !sound });
      messages.add(message);
      message.on('click', onClick);
      message.on('close', () => messages.delete(message));
      message.show();
    },
    openUrl: async (url) => {
      if (!isOurs(url) && !isMap(url) && !ADDRESS.test(url) && !isLocal(url)) throw new Error('This address is not on the allow list');
      await shell.openExternal(url);
    },
    openInstaller: async (path) => {
      // Linux has no common way to install a package: the person finds the file in its folder.
      if (platform === 'linux') return shell.showItemInFolder(path);
      const problem = await shell.openPath(path);
      if (problem) throw new Error('The installer did not open');
    },
    setOpenAtLogin: (on) => setOpenAtLogin(platform, on, process.env['APPIMAGE'] ?? process.execPath),
    saveFile: async (name, text) => {
      const { filePath } = await dialog.showSaveDialog({ defaultPath: join(app.getPath('documents'), name) });
      if (filePath) await writeFile(filePath, text);
      return Boolean(filePath);
    },
  };
}

function facts(platform: Platform): ReturnType<Machine['facts']> {
  const cpus = os.cpus();
  const displays = screen.getAllDisplays();
  const { size, scaleFactor } = screen.getPrimaryDisplay();
  return {
    name: os.hostname().slice(0, 200) || 'Computer', platform, osName: os.version().slice(0, 200), osVersion: os.release(), arch: os.arch(),
    ...(cpus[0] && { cpuModel: cpus[0].model.trim().slice(0, 200), cpuCores: cpus.length }),
    memoryMb: Math.round(os.totalmem() / 1_048_576), locale: app.getLocale(), timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    screens: displays.length, resolution: `${Math.round(size.width * scaleFactor)}x${Math.round(size.height * scaleFactor)}`,
  };
}
