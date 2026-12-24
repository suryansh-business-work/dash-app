import { describe, expect, it, vi } from 'vitest';
import { classifyPage, participantsFrom } from '../src/meet/classify.js';
import type { PageSnapshot } from '../src/meet/driver.js';
import { CHROMIUM_ARGS, ChromiumMeetBrowser, ChromiumMeetPage, browserEnv, launchChromium, launchOptions, type Launcher } from '../src/meet/chromium.js';
import { FakeChromium, FakeLocator, FakeTab } from './helpers/locator.js';
import { operations } from './helpers/quiet.js';

const page = (over: Partial<PageSnapshot> = {}): PageSnapshot => ({ text: '', leaveButton: false, nameInput: false, joinButton: false, peopleLabel: null, ...over });

describe('what the page is showing', () => {
  it('knows the call by its landmark, not by its text (anyone can type into the chat)', () => {
    expect(classifyPage(page({ leaveButton: true, peopleLabel: 'People 4', text: 'You have been removed. denied your request. The call has ended' }))).toEqual({ kind: 'IN_MEETING', participants: 3 });
    expect(classifyPage(page({ leaveButton: true }))).toEqual({ kind: 'IN_MEETING', participants: null });
  });

  it('counts the people, not the note taker', () => {
    expect(participantsFrom('Show everyone 1')).toBe(0);
    expect(participantsFrom('People 6')).toBe(5);
    expect(participantsFrom('Show everyone 0')).toBe(0);
    expect(participantsFrom('Show everyone')).toBeNull();
    expect(participantsFrom(null)).toBeNull();
  });

  it.each([
    ['Our systems have detected unusual traffic', 'VERIFICATION_REQUIRED'],
    ['Please verify that you’re a human', 'VERIFICATION_REQUIRED'],
    ['Check your meeting code', 'INVALID_LINK'],
    ['Invalid video call name', 'INVALID_LINK'],
    ['You can’t join this video call', 'SIGN_IN_REQUIRED'],
    ["You can't join this video call", 'SIGN_IN_REQUIRED'],
    ['Someone in the call denied your request to join', 'DENIED'],
    ['You can’t join this call', 'DENIED'],
  ])('is a failure for "%s"', (text, code) => {
    expect(classifyPage(page({ text }))).toEqual({ kind: 'FAILED', code });
  });

  it.each([
    ['You’ve been removed from the meeting', true],
    ["You've been removed from the meeting", true],
    ['The host removed you from the call', true],
    ['The call has ended', false],
    ['The meeting has ended for everyone', false],
    ['You left the meeting', false],
    ['Return to home screen', false],
  ])('is an end for "%s"', (text, removed) => {
    expect(classifyPage(page({ text }))).toEqual({ kind: 'ENDED', removed });
  });

  it('waits to be let in, is ready to join, or is still loading', () => {
    expect(classifyPage(page({ text: 'Asking to be let in…' }))).toEqual({ kind: 'WAITING' });
    expect(classifyPage(page({ text: 'You’ll join the call when someone lets you in' }))).toEqual({ kind: 'WAITING' });
    expect(classifyPage(page({ text: 'Waiting for the host to let you in' }))).toEqual({ kind: 'WAITING' });
    expect(classifyPage(page({ nameInput: true }))).toEqual({ kind: 'PRE_JOIN' });
    expect(classifyPage(page({ joinButton: true }))).toEqual({ kind: 'PRE_JOIN' });
    expect(classifyPage(page({ text: 'Getting ready…' }))).toEqual({ kind: 'LOADING' });
    expect(classifyPage(page({ text: 'Asking to be let in', joinButton: true }))).toEqual({ kind: 'WAITING' });
  });
});

const OPTIONS = { executablePath: '/usr/bin/chromium', sandbox: true, env: { PATH: '/usr/bin', DISPLAY: ':99', MEETING_WORKER_SECRET: 'secret-secret-secret-secret-secret', STT_API_KEY: 'key' } };

describe('the browser it starts', () => {
  it('is headful, in English, plays sound without a click, and gets no secret', () => {
    const options = launchOptions(OPTIONS, 'note_s1');
    expect(options).toMatchObject({ executablePath: '/usr/bin/chromium', headless: false, chromiumSandbox: true, args: [...CHROMIUM_ARGS] });
    expect(options.args).toEqual(expect.arrayContaining(['--lang=en-US', '--autoplay-policy=no-user-gesture-required', '--disable-dev-shm-usage']));
    expect(options.args).not.toContain('--use-fake-ui-for-media-stream');
    expect(options.env).toEqual({ PATH: '/usr/bin', DISPLAY: ':99', PULSE_SINK: 'note_s1' });
    expect(JSON.stringify(options)).not.toContain('secret-secret');
  });

  it('uses the browser Playwright installed unless told another', () => {
    expect(launchOptions({ ...OPTIONS, executablePath: undefined }, 's')).not.toHaveProperty('executablePath');
  });

  it('passes on only the variables a browser needs', () => {
    expect(browserEnv({ HOME: '/home/node', XDG_RUNTIME_DIR: '/tmp/run', PLAYWRIGHT_BROWSERS_PATH: '/ms-playwright', LANG: '', OTHER: 'x' }, 'sink')).toEqual({
      HOME: '/home/node',
      XDG_RUNTIME_DIR: '/tmp/run',
      PLAYWRIGHT_BROWSERS_PATH: '/ms-playwright',
      PULSE_SINK: 'sink',
    });
  });
});

describe('ChromiumMeetPage.snapshot', () => {
  it('reads the landmarks of a page in the call', async () => {
    const tab = new FakeTab();
    tab.show('body', new FakeLocator(1, 'Meeting details  Leave call'));
    tab.show('Leave call', new FakeLocator(1));
    tab.show('everyone', new FakeLocator(1, '4', 'Show everyone'));
    expect(await new ChromiumMeetPage(tab).snapshot()).toEqual({ text: 'Meeting details  Leave call', leaveButton: true, nameInput: false, joinButton: false, peopleLabel: 'Show everyone 4' });
  });

  it('reads the join screen', async () => {
    const tab = new FakeTab();
    tab.show('Your name', new FakeLocator(1));
    tab.show('button', new FakeLocator(1), 'Ask to join');
    const snapshot = await new ChromiumMeetPage(tab).snapshot();
    expect([snapshot.nameInput, snapshot.joinButton, snapshot.leaveButton, snapshot.peopleLabel]).toEqual([true, true, false, null]);
  });

  it('never throws: what it cannot read is empty', async () => {
    const tab = new FakeTab();
    tab.show('body', new FakeLocator(1)).innerText.mockRejectedValue(new Error('Target closed'));
    tab.show('Leave call', new FakeLocator(1)).count.mockRejectedValue(new Error('Target closed'));
    const people = tab.show('everyone', new FakeLocator(1));
    people.getAttribute.mockRejectedValue(new Error('Target closed'));
    people.innerText.mockRejectedValue(new Error('Target closed'));
    expect(await new ChromiumMeetPage(tab).snapshot()).toEqual({ text: '', leaveButton: false, nameInput: false, joinButton: false, peopleLabel: null });
  });

  it('keeps the badge alone when the people button has no label, and shortens long text', async () => {
    const tab = new FakeTab();
    tab.show('body', new FakeLocator(1, 'x'.repeat(25_000)));
    tab.show('People', new FakeLocator(1, '3', null));
    const snapshot = await new ChromiumMeetPage(tab).snapshot();
    expect(snapshot.peopleLabel).toBe('3');
    expect(snapshot.text).toHaveLength(20_000);
  });
});

describe('ChromiumMeetPage actions', () => {
  it('dismisses the devices prompt and turns the microphone and camera off', async () => {
    const tab = new FakeTab();
    const prompt = tab.show('button', new FakeLocator(1), 'Continue without microphone and camera');
    const mic = tab.show('Turn off microphone', new FakeLocator(1));
    const camera = tab.show('Turn off camera', new FakeLocator(1));
    await new ChromiumMeetPage(tab).prepare();
    for (const control of [prompt, mic, camera]) expect(control.click).toHaveBeenCalledTimes(1);
  });

  it('presses nothing that is not shown, and logs a press that failed', async () => {
    const tab = new FakeTab();
    tab.show('Turn off microphone', new FakeLocator(1)).click.mockRejectedValue(new Error('detached'));
    await new ChromiumMeetPage(tab).prepare();
    expect(operations()).toEqual(['meet.click_failed']);
  });

  it('types the name as a guest and asks to join (or presses Join now)', async () => {
    const tab = new FakeTab();
    const name = tab.show('Your name', new FakeLocator(1));
    const join = tab.show('button', new FakeLocator(1), 'Ask to join');
    expect(await new ChromiumMeetPage(tab).askToJoin('Note Taker')).toBe(true);
    expect(name.fill).toHaveBeenCalledWith('Note Taker', { timeout: 5_000 });
    expect(join.click).toHaveBeenCalled();

    const direct = new FakeTab();
    const now = direct.show('button', new FakeLocator(1), 'Join now');
    expect(await new ChromiumMeetPage(direct).askToJoin('Note Taker')).toBe(true);
    expect(now.click).toHaveBeenCalled();

    const none = new FakeTab();
    none.show('Your name', new FakeLocator(1));
    expect(await new ChromiumMeetPage(none).askToJoin('Note Taker')).toBe(false);
  });

  it('writes the consent message in the chat, opening it first when it is closed', async () => {
    const open = new FakeTab();
    const input = open.show('Send a message', new FakeLocator(1));
    expect(await new ChromiumMeetPage(open).sendChat('Recording for notes')).toBe(true);
    expect(input.fill).toHaveBeenCalledWith('Recording for notes', { timeout: 5_000 });
    expect(input.press).toHaveBeenCalledWith('Enter', { timeout: 5_000 });

    const closed = new FakeTab();
    const field = closed.show('Send a message', new FakeLocator(0));
    const opener = closed.show('Chat with everyone', new FakeLocator(1));
    expect(await new ChromiumMeetPage(closed).sendChat('Recording for notes')).toBe(true);
    expect(opener.click).toHaveBeenCalled();
    expect(field.waitFor).toHaveBeenCalledWith({ state: 'visible', timeout: 5_000 });

    expect(await new ChromiumMeetPage(new FakeTab()).sendChat('Recording for notes')).toBe(false);
  });

  it('presses Leave call only when it is there, and is gone once lost or closed', async () => {
    const tab = new FakeTab();
    await new ChromiumMeetPage(tab).leave();
    const leave = tab.show('Leave call', new FakeLocator(1));
    await new ChromiumMeetPage(tab).leave();
    expect(leave.click).toHaveBeenCalledTimes(1);

    const gone = new ChromiumMeetPage(tab);
    expect(gone.gone).toBe(false);
    tab.closed = true;
    expect(gone.gone).toBe(true);
    const lost = new ChromiumMeetPage(new FakeTab());
    lost.markLost();
    expect(lost.gone).toBe(true);
  });
});

describe('ChromiumMeetBrowser and launchChromium', () => {
  it('opens the meeting in a new tab, and knows when the tab crashes or closes', async () => {
    const chromium = new FakeChromium();
    const browser = new ChromiumMeetBrowser(chromium, chromium.context);
    const first = await browser.open('https://meet.google.com/abc-defg-hij');
    const tab = chromium.context.tabs[0] as FakeTab;
    expect(tab.goto).toHaveBeenCalledWith('https://meet.google.com/abc-defg-hij', { timeout: 45_000, waitUntil: 'domcontentloaded' });
    tab.raise('crash');
    expect(first.gone).toBe(true);
    const second = await browser.open('https://meet.google.com/abc-defg-hij');
    (chromium.context.tabs[1] as FakeTab).raise('close');
    expect(second.gone).toBe(true);
  });

  it('marks every page lost when the browser disconnects, and closes the browser', async () => {
    const chromium = new FakeChromium();
    const browser = new ChromiumMeetBrowser(chromium, chromium.context);
    const open = await browser.open('https://meet.google.com/abc-defg-hij');
    chromium.disconnect();
    expect(open.gone).toBe(true);
    await browser.close();
    expect(chromium.close).toHaveBeenCalled();
  });

  it('starts a browser with no permission granted, so the camera and microphone stay off', async () => {
    const chromium = new FakeChromium();
    const launcher: Launcher = { launch: vi.fn(async () => chromium) };
    expect(await launchChromium(OPTIONS, 'note_s1', launcher)).toBeInstanceOf(ChromiumMeetBrowser);
    expect(launcher.launch).toHaveBeenCalledWith(launchOptions(OPTIONS, 'note_s1'));
    expect(chromium.newContext).toHaveBeenCalledWith({ permissions: [], locale: 'en-US', viewport: { width: 1280, height: 720 }, acceptDownloads: false });
  });

  it('closes the browser when its context cannot be made, and fails when the executable is missing', async () => {
    const chromium = new FakeChromium();
    chromium.newContext.mockRejectedValue(new Error('context failed'));
    chromium.close.mockRejectedValue(new Error('already gone'));
    await expect(launchChromium(OPTIONS, 'sink', { launch: async () => chromium })).rejects.toThrow('context failed');
    expect(chromium.close).toHaveBeenCalled();
    await expect(launchChromium({ ...OPTIONS, executablePath: '/nonexistent/chromium' }, 'sink')).rejects.toThrow();
  });
});
