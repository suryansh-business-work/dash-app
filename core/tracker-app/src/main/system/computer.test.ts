import { readFileSync } from 'node:fs';
import os from 'node:os';
import { join } from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Platform, Settings } from '../../shared/api.ts';
import { settingsOf } from '../test/answers.ts';
import * as electron from '../test/electron.ts';
import { temp } from '../test/temp.ts';
import { computer } from './computer.ts';
import type { Helper } from './helper.ts';
import { pictureTaker } from './pictures.ts';
import * as place from './windowsPlace.ts';

vi.mock('electron', () => import('../test/electron.ts'));

beforeEach(() => {
  electron.Notification.all = [];
  electron.app.isPackaged = true;
  // Electron adds this to Node.
  Object.assign(process, { resourcesPath: '/res' });
});

function setup(platform: Platform = 'win32') {
  const onClick = vi.fn();
  const helper = { photo: vi.fn(async () => null), place: vi.fn(async () => ({ latitude: 1, longitude: 2, accuracy: 3 })) };
  return { machine: computer({ platform, log: vi.fn(), helper: helper as unknown as Helper, onClick }), onClick, helper };
}

describe('the computer', () => {
  it('says how it is', () => {
    const { machine } = setup();
    expect([machine.idleMs(), machine.locked(), machine.online()]).toEqual([12_000, false, true]);
    electron.powerMonitor.getSystemIdleState.mockReturnValueOnce('locked');
    expect(machine.locked()).toBe(true);
    expect(Math.abs(machine.clock.now() - Date.now())).toBeLessThan(1000);
    expect(machine.clock.mono()).toBeGreaterThan(0);
    vi.spyOn(os, 'uptime').mockReturnValue(7);
    expect(setup('linux').machine.clock.mono()).toBe(7000);
  });

  it('tells the server a few facts about itself, and no serial number', () => {
    const { machine } = setup();
    vi.spyOn(os, 'hostname').mockReturnValueOnce('');
    vi.spyOn(os, 'cpus').mockReturnValueOnce([]);
    const bare = machine.facts();
    expect([bare.name, 'cpuModel' in bare]).toEqual(['Computer', false]);
    vi.spyOn(os, 'cpus').mockReturnValueOnce([{ model: ' Fast 9 ' }, { model: 'x' }] as os.CpuInfo[]);
    const facts = machine.facts();
    expect(facts).toMatchObject({ platform: 'win32', cpuModel: 'Fast 9', cpuCores: 2, locale: 'en-US', screens: 2, resolution: '1000x500' });
    expect(Object.keys(facts).toSorted()).toEqual(['arch', 'cpuCores', 'cpuModel', 'locale', 'memoryMb', 'name', 'osName', 'osVersion', 'platform', 'resolution', 'screens', 'timeZone']);
  });

  it('shows messages with or without a sound, and a press opens the app', () => {
    const { machine, onClick } = setup();
    machine.notify('One', 'Text');
    machine.notify('Two', 'Text', true);
    electron.Notification.isSupported.mockReturnValueOnce(false);
    machine.notify('Three', 'Text');
    expect(electron.Notification.all.map(({ options }) => options)).toEqual([{ title: 'One', body: 'Text', silent: true }, { title: 'Two', body: 'Text', silent: false }]);
    const [message] = electron.Notification.all;
    expect(message!.show).toHaveBeenCalled();
    message!.emit('click');
    message!.emit('close');
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it('opens only addresses of ours and mail', async () => {
    const { machine } = setup();
    for (const url of ['https://tracker.dashapp.cloud/my-time', 'mailto:help@acme.example', 'https://www.openstreetmap.org/?mlat=1&mlon=2#map=16/1/2']) await machine.openUrl(url);
    const wrong = ['https://evil.test', 'http://tracker.dashapp.cloud', 'file:///C:/Windows', 'ms-settings:', 'mailto:a@b?body=x', 'https://dashapp.cloud.evil.test', 'http://localhost:9126/x', 'x'];
    for (const url of wrong) await expect(machine.openUrl(url)).rejects.toThrow('allow list');
    expect(electron.shell.openExternal.mock.calls.map(([url]) => url)).toEqual(['https://tracker.dashapp.cloud/my-time', 'mailto:help@acme.example', 'https://www.openstreetmap.org/?mlat=1&mlon=2#map=16/1/2']);
    electron.app.isPackaged = false;
    await machine.openUrl('http://localhost:9126/x');
    await expect(machine.openUrl('x')).rejects.toThrow('allow list');
  });

  it('starts an installer, or shows it on Linux', async () => {
    const { machine } = setup();
    await machine.openInstaller('a.exe');
    expect(electron.shell.openPath).toHaveBeenCalledWith('a.exe');
    electron.shell.openPath.mockResolvedValueOnce('No application');
    await expect(machine.openInstaller('a.exe')).rejects.toThrow('did not open');
    await setup('linux').machine.openInstaller('a.AppImage');
    expect(electron.shell.showItemInFolder).toHaveBeenCalledWith('a.AppImage');
  });

  it('asks Windows itself for the place, and the helper elsewhere', async () => {
    vi.spyOn(place, 'windowsPlace').mockResolvedValue(null);
    expect(await setup().machine.locate()).toBeNull();
    expect(await setup('darwin').machine.locate()).toEqual({ latitude: 1, longitude: 2, accuracy: 3 });
  });

  it('passes the settings of the system on', async () => {
    const { machine } = setup();
    expect(machine.permissions(settingsOf({ location: { enabled: true } }))).toEqual([{ kind: 'location', state: 'unknown' }]);
    await machine.openPermission('location');
    expect(electron.shell.openExternal).toHaveBeenCalledWith('ms-settings:privacy-location');
    machine.setOpenAtLogin(true);
    expect(electron.app.setLoginItemSettings).toHaveBeenCalledWith({ openAtLogin: true, args: ['--hidden'] });
  });

  it('writes a file where the person says, or not at all', async () => {
    const { machine } = setup();
    expect(await machine.saveFile('days.csv', 'x')).toBe(false);
    expect(electron.dialog.showSaveDialog).toHaveBeenCalledWith({ defaultPath: join('/documents', 'days.csv') });
    const filePath = join(temp(), 'mine.csv');
    electron.dialog.showSaveDialog.mockResolvedValueOnce({ filePath });
    expect([await machine.saveFile('days.csv', 'a,b'), readFileSync(filePath, 'utf8')]).toEqual([true, 'a,b']);
  });

  it('takes pictures with the photo of the helper', async () => {
    const { machine, helper } = setup();
    electron.desktopCapturer.getSources.mockResolvedValueOnce([{ display_id: '2', thumbnail: new electron.FakeImage(100, 50) }]);
    expect(await machine.pictures(settingsOf().screenshots, 'top-left')).toHaveLength(1);
    expect(helper.photo).toHaveBeenCalled();
  });
});

describe('pictures of the screens', () => {
  const shots = (change: Partial<Settings['screenshots']> = {}) => ({ ...settingsOf().screenshots, maxWidth: 1000, ...change });
  const { getSources } = electron.desktopCapturer;
  const FACE = 'data:image/jpeg;base64,AAAA';
  const screens = () => getSources.mockResolvedValue([
    { display_id: '1', thumbnail: new electron.FakeImage(1920, 1080) }, { display_id: '2', thumbnail: new electron.FakeImage(1000, 500) }, { display_id: '3', thumbnail: new electron.FakeImage(0, 0) },
  ]);
  const taken = async (...args: Parameters<ReturnType<typeof pictureTaker>>) => (await pictureTaker(async () => FACE, vi.fn())(...args)).map(({ bytes, ...rest }) => ({ ...rest, how: Buffer.from(bytes).toString() }));

  it('come one per screen that is on, the main one first, no wider than allowed', async () => {
    screens();
    const photo = vi.fn(async () => FACE);
    const result = await pictureTaker(photo, vi.fn())(shots(), null);
    expect(result.map(({ width, height, webcam }) => [width, height, webcam])).toEqual([[1000, 500, false], [1000, 563, false]]);
    expect(photo).not.toHaveBeenCalled();
    expect(getSources).toHaveBeenCalledWith({ types: ['screen'], thumbnailSize: { width: 1000, height: 1080 } });
  });

  it('are made small and written out again when they must be blurred, so that no text is left', async () => {
    screens();
    const [first] = await taken(shots({ blur: true }), null);
    expect(first!.how).toBe('42x21 written 1000x500 q80');
  });

  it('carry the photo on the first screen only, after the blur', async () => {
    screens();
    const [first, second] = await taken(shots({ blur: true }), 'top-right');
    expect([first!.webcam, first!.how, second!.webcam]).toEqual([true, 'with photo q80', false]);
    expect(electron.nativeImage.createFromDataURL).toHaveBeenCalledWith(FACE);
    const [without] = await pictureTaker(async () => null, vi.fn())(shots(), 'top-right');
    expect(without!.webcam).toBe(false);
  });

  it('makes a small picture of each, also of a screen that stands upright', async () => {
    electron.desktopCapturer.getSources.mockResolvedValue([{ display_id: '2', thumbnail: new electron.FakeImage(1000, 500) }, { display_id: '1', thumbnail: new electron.FakeImage(500, 1000) }]);
    const small = await pictureTaker(async () => null, vi.fn())(shots(), null);
    expect(small.map(({ width, height, thumb }) => [width, height, String(thumb)])).toEqual([[1000, 500, '320x160 q60'], [500, 1000, expect.stringMatching(/^\d+x320 q60$/)]]);
  });

  it('are made smaller when a file would be too large', async () => {
    const image = new electron.FakeImage(1000, 500);
    image.toJPEG = (quality) => Buffer.alloc(quality === 100 ? 10_000_001 : 5);
    getSources.mockResolvedValue([{ display_id: '2', thumbnail: image }]);
    expect((await small(shots({ quality: 100 }), null))[0]!.how).toHaveLength(5);
  });

  it('are none when the system gives none, and then the camera stays closed', async () => {
    const photo = vi.fn(async () => FACE);
    const log = vi.fn();
    getSources.mockResolvedValue([]);
    expect(await pictureTaker(photo, log)(shots(), 'top-left')).toEqual([]);
    getSources.mockRejectedValue(new TypeError('denied'));
    expect(await pictureTaker(photo, log)(shots(), 'top-left')).toEqual([]);
    expect(photo).not.toHaveBeenCalled();
    expect(log).toHaveBeenCalledWith('picture.failed', { reason: 'TypeError' });
  });
});
