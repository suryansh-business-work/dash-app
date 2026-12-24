import { chromium, type LaunchOptions } from 'playwright-core';
import { errorName, log } from '../log.js';
import type { MeetBrowser, MeetPage, PageSnapshot } from './driver.js';

/**
 * Google Meet in a real, headful Chromium (inside Xvfb): Meet turns many headless browsers away. The browser joins as
 * an anonymous guest with no camera and no microphone (the context grants no permission at all) and its sound goes to
 * the session's own PulseAudio sink.
 *
 * Nothing here hides that it is automated or answers a verification page.
 */

/** The parts of a Playwright Locator used here. */
export interface LocatorLike {
  count: () => Promise<number>;
  first: () => LocatorLike;
  click: (options?: { timeout?: number }) => Promise<void>;
  fill: (value: string, options?: { timeout?: number }) => Promise<void>;
  press: (key: string, options?: { timeout?: number }) => Promise<void>;
  innerText: (options?: { timeout?: number }) => Promise<string>;
  getAttribute: (name: string, options?: { timeout?: number }) => Promise<string | null>;
  waitFor: (options?: { state?: 'visible'; timeout?: number }) => Promise<void>;
}

/** The parts of a Playwright Page used here. */
export interface PageLike {
  locator: (selector: string, options?: { hasText?: RegExp }) => LocatorLike;
  isClosed: () => boolean;
}

export interface TabLike extends PageLike {
  goto: (url: string, options?: { timeout?: number; waitUntil?: 'domcontentloaded' }) => Promise<unknown>;
  on(event: 'crash', listener: () => void): unknown;
  on(event: 'close', listener: () => void): unknown;
}

export interface ContextLike {
  newPage: () => Promise<TabLike>;
}

export interface BrowserLike {
  newContext: (options: { permissions: string[]; locale: string; viewport: { width: number; height: number }; acceptDownloads: boolean }) => Promise<ContextLike>;
  on(event: 'disconnected', listener: () => void): unknown;
  close: () => Promise<void>;
}

export interface Launcher {
  launch: (options: LaunchOptions) => Promise<BrowserLike>;
}

export interface ChromiumOptions {
  /** A browser to use instead of the one Playwright installed. */
  executablePath: string | undefined;
  sandbox: boolean;
  env: NodeJS.ProcessEnv;
}

const STEP_MS = 5_000;
const LAUNCH_MS = 60_000;
const OPEN_MS = 45_000;
const MAX_TEXT = 20_000;

const LEAVE = '[aria-label="Leave call" i]';
const NAME = 'input[aria-label="Your name" i], input[placeholder="Your name" i]';
const JOIN = /^\s*(ask to join|join now)\s*$/i;
const PEOPLE = 'button[aria-label*="everyone" i], button[aria-label^="People" i]';
const DEVICES_PROMPT = /continue without (microphone and camera|mic and camera)/i;
const DEVICES_ON = ['[aria-label^="Turn off microphone" i]', '[aria-label^="Turn off camera" i]'];
const CHAT_OPEN = '[aria-label^="Chat with everyone" i], [aria-label^="Open chat" i]';
const CHAT_INPUT = 'textarea[aria-label*="Send a message" i]';

/** Only what the browser needs: the worker's own environment holds the shared secret and the speech key. */
const PASSED_ENV = ['PATH', 'HOME', 'DISPLAY', 'XDG_RUNTIME_DIR', 'PULSE_SERVER', 'PLAYWRIGHT_BROWSERS_PATH', 'LANG', 'TZ'];

export const CHROMIUM_ARGS: readonly string[] = [
  '--lang=en-US',
  '--autoplay-policy=no-user-gesture-required',
  '--no-first-run',
  '--no-default-browser-check',
  '--disable-sync',
  '--disable-background-networking',
  '--disable-component-update',
  '--disable-dev-shm-usage',
  '--password-store=basic',
];

export function browserEnv(env: NodeJS.ProcessEnv, sink: string): Record<string, string> {
  const picked = PASSED_ENV.flatMap((key) => (env[key] ? [[key, env[key]] as const] : []));
  return { ...Object.fromEntries(picked), PULSE_SINK: sink };
}

export function launchOptions(options: ChromiumOptions, sink: string): LaunchOptions {
  return {
    ...(options.executablePath ? { executablePath: options.executablePath } : {}),
    headless: false,
    chromiumSandbox: options.sandbox,
    args: [...CHROMIUM_ARGS],
    env: browserEnv(options.env, sink),
    timeout: LAUNCH_MS,
  };
}

const countOf = (locator: LocatorLike): Promise<number> => locator.count().catch(() => 0);

export class ChromiumMeetPage implements MeetPage {
  private readonly page: PageLike;
  private lost = false;

  constructor(page: PageLike) {
    this.page = page;
  }

  get gone(): boolean {
    return this.lost || this.page.isClosed();
  }

  markLost(): void {
    this.lost = true;
  }

  async snapshot(): Promise<PageSnapshot> {
    const [text, leave, name, join, peopleLabel] = await Promise.all([
      this.page.locator('body').innerText({ timeout: STEP_MS }).catch(() => ''),
      countOf(this.page.locator(LEAVE)),
      countOf(this.page.locator(NAME)),
      countOf(this.page.locator('button', { hasText: JOIN })),
      this.peopleLabel(),
    ]);
    return { text: text.slice(0, MAX_TEXT), leaveButton: leave > 0, nameInput: name > 0, joinButton: join > 0, peopleLabel };
  }

  private async peopleLabel(): Promise<string | null> {
    const button = this.page.locator(PEOPLE).first();
    if ((await countOf(button)) === 0) return null;
    const [label, badge] = await Promise.all([
      button.getAttribute('aria-label', { timeout: STEP_MS }).catch(() => null),
      button.innerText({ timeout: STEP_MS }).catch(() => ''),
    ]);
    return `${label ?? ''} ${badge}`.trim() || null;
  }

  async prepare(): Promise<void> {
    await this.clickIfShown(this.page.locator('button', { hasText: DEVICES_PROMPT }), 'devices_prompt');
    for (const selector of DEVICES_ON) await this.clickIfShown(this.page.locator(selector), 'device_off');
  }

  private async clickIfShown(locator: LocatorLike, target: string): Promise<void> {
    if ((await countOf(locator)) === 0) return;
    await locator
      .first()
      .click({ timeout: STEP_MS })
      .catch((error: unknown) => log.warn('meet.click_failed', { target, name: errorName(error) }));
  }

  async askToJoin(displayName: string): Promise<boolean> {
    const input = this.page.locator(NAME).first();
    if ((await countOf(input)) > 0) await input.fill(displayName, { timeout: STEP_MS });
    const join = this.page.locator('button', { hasText: JOIN }).first();
    if ((await countOf(join)) === 0) return false;
    await join.click({ timeout: STEP_MS });
    return true;
  }

  async sendChat(message: string): Promise<boolean> {
    const input = this.page.locator(CHAT_INPUT).first();
    if ((await countOf(input)) === 0) {
      const opener = this.page.locator(CHAT_OPEN).first();
      if ((await countOf(opener)) === 0) return false;
      await opener.click({ timeout: STEP_MS });
      await input.waitFor({ state: 'visible', timeout: STEP_MS });
    }
    await input.fill(message, { timeout: STEP_MS });
    await input.press('Enter', { timeout: STEP_MS });
    return true;
  }

  async leave(): Promise<void> {
    const button = this.page.locator(LEAVE).first();
    if ((await countOf(button)) > 0) await button.click({ timeout: STEP_MS });
  }
}

export class ChromiumMeetBrowser implements MeetBrowser {
  private readonly browser: BrowserLike;
  private readonly context: ContextLike;
  private readonly pages: ChromiumMeetPage[] = [];

  constructor(browser: BrowserLike, context: ContextLike) {
    this.browser = browser;
    this.context = context;
    browser.on('disconnected', () => {
      for (const page of this.pages) page.markLost();
    });
  }

  async open(url: string): Promise<MeetPage> {
    const tab = await this.context.newPage();
    const page = new ChromiumMeetPage(tab);
    this.pages.push(page);
    tab.on('crash', () => page.markLost());
    tab.on('close', () => page.markLost());
    await tab.goto(url, { timeout: OPEN_MS, waitUntil: 'domcontentloaded' });
    return page;
  }

  async close(): Promise<void> {
    await this.browser.close();
  }
}

/** One browser process per session: a crash takes nothing else with it. */
export async function launchChromium(options: ChromiumOptions, sink: string, launcher: Launcher = chromium): Promise<MeetBrowser> {
  const browser = await launcher.launch(launchOptions(options, sink));
  try {
    const context = await browser.newContext({ permissions: [], locale: 'en-US', viewport: { width: 1280, height: 720 }, acceptDownloads: false });
    return new ChromiumMeetBrowser(browser, context);
  } catch (error) {
    await browser.close().catch(() => undefined);
    throw error;
  }
}
