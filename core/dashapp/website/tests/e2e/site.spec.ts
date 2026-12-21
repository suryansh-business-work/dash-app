// Read-only browser checks. Safe against production (`BASE_URL=https://dashapp.cloud npm run test:e2e -- site`):
// nothing here submits a form with valid data, so no lead is ever written.
import { expect, test, type Page } from '@playwright/test';

const PAGES: [path: string, h1: RegExp][] = [
  ['/', /AI Agents Build Your App/],
  ['/ai', /agents on the team/],
  ['/platform', /./],
  ['/mvp-development', /./],
  ['/market-validation', /./],
  ['/tech-stacks', /./],
  ['/solutions', /./],
  ['/pricing', /See the cost before the meeting/],
  ['/about', /./],
  ['/contact', /./],
  ['/build-your-mvp', /Scope your MVP in seven steps/],
  ['/privacy', /^Privacy notice$/],
];

function watch(page: Page): string[] {
  const problems: string[] = [];
  page.on('console', (m) => m.type() === 'error' && problems.push(m.text()));
  page.on('pageerror', (e) => problems.push(e.message));
  return problems;
}

test.describe('website', () => {
  for (const [path, h1] of PAGES) {
    test(`${path} renders with no console errors or CSP violations`, async ({ page }) => {
      const problems = watch(page);
      const res = await page.goto(path);
      expect(res?.status()).toBe(200);
      await expect(page).toHaveTitle(/DashApp/);
      await expect(page.getByRole('heading', { level: 1 })).toHaveText(h1);
      expect(problems).toEqual([]);
    });
  }

  test('skip link, navigation and the header CTA', async ({ page, isMobile }) => {
    await page.goto('/');
    await page.keyboard.press('Tab');
    await expect(page.getByRole('link', { name: 'Skip to content' })).toBeFocused();
    if (isMobile) {
      await page.locator('.menu summary').click();
      await page.locator('.menu__panel').getByRole('link', { name: 'Pricing' }).click();
    } else {
      await page.locator('header').getByRole('link', { name: 'Pricing' }).click();
    }
    await expect(page).toHaveURL(/\/pricing$/);
    await expect(page.locator('#booking-form')).toBeAttached();
  });

  test('hero pipeline tabs switch with the mouse and the keyboard', async ({ page }) => {
    await page.goto('/');
    const tabs = page.getByRole('tablist', { name: 'From idea to scale' }).getByRole('tab');
    await expect(tabs).toHaveCount(5);
    await tabs.nth(2).click();
    await expect(tabs.nth(2)).toHaveAttribute('aria-selected', 'true');
    await page.keyboard.press('ArrowDown');
    await expect(tabs.nth(3)).toHaveAttribute('aria-selected', 'true');
    await expect(tabs.nth(3)).toBeFocused();
    await page.keyboard.press('Home');
    await expect(tabs.nth(0)).toHaveAttribute('aria-selected', 'true');
  });

  test('the home films have our player, captions and an SRT, and the slider switches between them', async ({ page }) => {
    const problems = watch(page);
    await page.goto('/');
    const films = page.getByRole('region', { name: 'DashApp films' });
    const tabs = films.getByRole('tablist', { name: 'Choose a film' }).getByRole('tab');
    await expect(tabs).toHaveCount(3);
    const first = films.getByRole('tabpanel');
    await expect(first.locator('video')).not.toHaveAttribute('controls', /.*/);
    await expect(first.getByRole('button', { name: /^Play: / })).toBeVisible();
    for (const file of ['dashapp-video-1', 'dashapp-video-2', 'dashapp-video-3']) {
      for (const [extension, type] of [['mp4', 'video/mp4'], ['jpg', 'image/jpeg'], ['vtt', 'text/vtt'], ['srt', '']] as const) {
        const res = await page.request.head(`/media/${file}.${extension}`);
        expect(res.status(), `${file}.${extension}`).toBe(200);
        expect(res.headers()['content-type']).toContain(type);
      }
    }
    const captions = first.getByRole('button', { name: 'CC' });
    await expect(captions).toHaveAttribute('aria-pressed', 'true');
    await captions.press('c');
    await expect(captions).toHaveAttribute('aria-pressed', 'false');
    await expect(first.getByRole('link', { name: 'SRT' })).toHaveAttribute('href', '/media/dashapp-video-3.srt');
    await tabs.nth(1).click();
    await expect(tabs.nth(1)).toHaveAttribute('aria-selected', 'true');
    await expect(films.getByRole('tabpanel').getByRole('link', { name: 'SRT' })).toHaveAttribute('href', '/media/dashapp-video-1.srt');
    await tabs.nth(1).press('ArrowRight');
    await expect(tabs.nth(2)).toBeFocused();
    await expect(films.getByRole('tabpanel').getByRole('link', { name: 'SRT' })).toHaveAttribute('href', '/media/dashapp-video-2.srt');
    await tabs.nth(2).press('ArrowRight');
    await expect(tabs.nth(0)).toBeFocused();
    expect(problems).toEqual([]);
  });

  test('a playing film floats at the bottom when scrolled past, and can be minimized and closed', async ({ page }) => {
    const problems = watch(page);
    await page.goto('/');
    const films = page.getByRole('region', { name: 'DashApp films' });
    const player = films.locator('[data-slide].is-active [data-player]');
    await expect(player.getByRole('button', { name: 'Mute' })).toBeVisible();
    await player.getByRole('button', { name: 'Mute' }).click();
    await expect(player.getByRole('button', { name: 'Unmute' })).toHaveAttribute('data-tip', 'Unmute (M)');

    // Not every test browser can decode MP4, so the film is only said to be playing.
    await player.locator('video').evaluate((video) => {
      Object.defineProperty(video, 'paused', { configurable: true, get: () => false });
      video.dispatchEvent(new Event('play'));
    });
    await expect(player.getByRole('button', { name: 'Pause' })).toBeVisible();
    await page.evaluate(() => window.scrollTo({ top: document.body.scrollHeight, behavior: 'instant' }));
    await expect(player).toHaveClass(/is-mini/);
    await expect(player).toBeInViewport({ ratio: 1 });
    const size = page.viewportSize()!;
    const floating = (await player.boundingBox())!;
    expect(size.height - floating.y - floating.height).toBeLessThan(40);

    await player.getByRole('button', { name: 'Minimize' }).click();
    await expect(player.locator('video')).toBeHidden();
    await expect(player).toBeInViewport({ ratio: 1 });
    await player.getByRole('button', { name: 'Expand' }).click();
    await expect(player.locator('video')).toBeVisible();

    await player.getByRole('button', { name: 'Close' }).click();
    await expect(player).not.toHaveClass(/is-mini/);
    await expect(player).not.toBeInViewport();
    expect(problems).toEqual([]);
  });

  test('the transcript drawer lists the film, seeks and closes; the mini player opens by its button', async ({ page }) => {
    const problems = watch(page);
    await page.goto('/');
    const films = page.getByRole('region', { name: 'DashApp films' });
    const player = films.locator('[data-slide].is-active [data-player]');
    const opener = player.getByRole('button', { name: 'Transcript' });
    await opener.click();
    await expect(opener).toHaveAttribute('aria-expanded', 'true');
    const drawer = page.getByRole('dialog', { name: 'Transcript' });
    await expect(drawer.getByRole('button', { name: 'Close transcript' })).toBeFocused();
    const third = drawer.getByRole('listitem').nth(2).getByRole('button');
    await expect(third).toContainText('She wants her own app.');
    await third.click();
    await expect.poll(() => player.locator('video').evaluate((v: HTMLVideoElement) => v.currentTime)).toBeGreaterThan(7);
    await expect(third).toHaveAttribute('aria-current', 'true');
    await drawer.getByRole('button', { name: 'Close transcript' }).press('Escape');
    await expect(drawer).toBeHidden();
    await expect(opener).toBeFocused();

    await player.getByRole('button', { name: 'Mini player' }).click();
    await expect(player).toHaveClass(/is-mini/);
    await expect(player).toBeInViewport({ ratio: 1 });
    await player.getByRole('button', { name: 'Back to page' }).click();
    await expect(player).not.toHaveClass(/is-mini/);
    expect(problems).toEqual([]);
  });

  test('the agent demo shows one example at a time', async ({ page }) => {
    await page.goto('/ai');
    const tabs = page.getByRole('tablist', { name: 'Agents at work' }).getByRole('tab');
    await expect(tabs).toHaveCount(4);
    await expect(page.getByRole('tabpanel', { name: 'WhatsApp agent' })).toBeVisible();
    await tabs.nth(1).click();
    await expect(page.getByRole('tabpanel', { name: 'Workflow decision' })).toContainText('a person');
    await expect(page.getByRole('tabpanel', { name: 'WhatsApp agent' })).toBeHidden();
  });

  test('theme toggle switches and remembers the colour theme', async ({ page }) => {
    await page.goto('/');
    const before = await page.locator('html').getAttribute('data-theme');
    await page.locator('[data-theme-toggle]').click();
    const after = await page.locator('html').getAttribute('data-theme');
    expect(after).not.toBe(before);
    await page.reload();
    await expect(page.locator('html')).toHaveAttribute('data-theme', after ?? '');
  });

  test('the MVP builder walks every step and shows the launch plan', async ({ page }) => {
    await page.goto('/build-your-mvp');
    const next = page.locator('#builder-form [data-next]');
    await next.click();
    await expect(page.locator('#mb-step-error')).toContainText('at least 30 characters');
    await page.locator('#mb-idea').fill('A booking app for yoga studios. Members book a class, pay a deposit and get an SMS reminder.');
    await next.click();
    for (const group of ['Industry', 'Platforms', 'Features']) {
      await next.click();
      await expect(page.locator('#mb-step-error')).not.toBeEmpty();
      await page.getByRole('group', { name: group }).locator('label').first().click();
      await next.click();
    }
    await next.click(); // business modules are optional
    await page.getByRole('group', { name: 'Who the app is for' }).locator('label').first().click();
    await next.click();
    await expect(page.getByRole('heading', { name: /Review your MVP scope/ })).toBeVisible();
    await expect(page.locator('#builder-form [data-plan]')).toContainText('30 days');
    await expect(page.getByRole('button', { name: 'Submit enquiry' })).toBeVisible();
    await page.locator('#builder-form [data-back]').click();
    await expect(page.getByRole('heading', { name: /Define your target audience/ })).toBeVisible();
  });

  test('the build floor walks the days as the page scrolls', async ({ page }) => {
    const problems = watch(page);
    await page.goto('/');
    const floor = page.locator('[data-floor]');
    // The section is several screens tall; start at its top, where nothing has shipped yet.
    await floor.evaluate((el) => window.scrollTo(0, el.getBoundingClientRect().top + window.scrollY));
    await expect(floor).toHaveClass(/floor--(ready|static)/, { timeout: 15_000 });
    await expect(floor.locator('.bay')).toHaveCount(16);
    if (await floor.evaluate((el) => el.classList.contains('floor--ready'))) {
      await expect(floor.locator('canvas')).toBeVisible();
      await expect(page.locator('[data-floor-count]')).toHaveText('0');
      await floor.evaluate((el) => window.scrollTo(0, el.getBoundingClientRect().bottom + window.scrollY - window.innerHeight));
      await expect(page.locator('[data-floor-count]')).toHaveText('16', { timeout: 10_000 });
      await expect(page.locator('[data-floor-day]')).toHaveText('Live everywhere');
      await expect(floor.locator('[data-floor-step].is-active')).toContainText('Every lamp is green');
    } else {
      await expect(floor.locator('.bay').first()).toBeVisible();
    }
    expect(problems).toEqual([]);
  });

  test('reduced motion shows the build floor as a static list', async ({ browser }) => {
    const ctx = await browser.newContext({ reducedMotion: 'reduce' });
    const page = await ctx.newPage();
    await page.goto('/');
    const floor = page.locator('[data-floor]');
    await floor.scrollIntoViewIfNeeded();
    await expect(floor.locator('.bay').nth(15)).toBeVisible();
    await expect(floor.locator('canvas')).toHaveCount(0);
    await expect(floor.getByRole('heading', { name: 'Two lamps stay on' })).toBeVisible();
    await ctx.close();
  });

  test('reduced motion shows every section without animation', async ({ browser }) => {
    const ctx = await browser.newContext({ reducedMotion: 'reduce' });
    const page = await ctx.newPage();
    await page.goto('/');
    await expect(page.locator('html')).not.toHaveClass(/motion/);
    await expect(page.getByRole('heading', { name: /Start Small/ })).toBeVisible();
    await ctx.close();
  });

  test('no horizontal scroll at 320px', async ({ browser }) => {
    const ctx = await browser.newContext({ viewport: { width: 320, height: 640 } });
    const page = await ctx.newPage();
    for (const [path] of PAGES) {
      await page.goto(path);
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      expect(overflow, path).toBeLessThanOrEqual(0);
    }
    await ctx.close();
  });

  test('404 page', async ({ page }) => {
    const missing = await page.goto('/does-not-exist');
    expect(missing?.status()).toBe(404);
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Page not found');
  });

  test('form validates inline and sends nothing while a field is invalid', async ({ page }) => {
    const posts: string[] = [];
    page.on('request', (r) => r.method() === 'POST' && posts.push(r.url()));
    await page.goto('/contact');
    const email = page.getByLabel('Work email');
    await email.fill('not-an-email');
    await email.blur();
    await expect(page.locator('#cf-email-error')).toHaveText('Enter a valid email address.');
    await expect(email).toHaveAttribute('aria-invalid', 'true');
    await email.fill('asha@acme.com');
    await expect(page.locator('#cf-email-error')).toHaveText('');
    await expect(email).toHaveAttribute('aria-invalid', 'false');
    await page.getByLabel('What do you want to build?').fill('short');
    await expect(page.locator('#cf-message-count')).toHaveText('5 / 3500');
    await page.getByRole('button', { name: 'Send message' }).click();
    await expect(page.locator('#cf-status')).toHaveText('Please fix the highlighted fields.');
    await expect(page.locator('#cf-name-error')).toHaveText('Enter your name.');
    await expect(page.locator('#cf-message-error')).toHaveText('Write a message of 10 to 3500 characters.');
    await expect(page.getByLabel('Name')).toBeFocused();
    await expect(page.getByLabel('What do you want to build?')).toHaveValue('short');
    expect(posts).toEqual([]);
  });

  test('mega menu groups pages with icons and descriptions', async ({ page, isMobile }) => {
    await page.goto('/');
    if (isMobile) {
      await page.locator('.menu summary').click();
      const panel = page.locator('.menu__panel');
      await expect(panel.getByRole('region', { name: 'Solutions' })).toBeVisible();
      await panel.getByRole('link', { name: /E-commerce/ }).click();
    } else {
      const solutions = page.locator('header details[data-mega="solutions"]');
      await solutions.locator('summary').click();
      await expect(solutions).toHaveAttribute('open', '');
      const item = solutions.getByRole('link', { name: /E-commerce/ });
      await expect(item.locator('svg')).toBeAttached();
      await expect(item).toContainText('A native shopping app');
      // Only one panel is open at a time, and Escape closes it.
      await page.locator('header details[data-mega="platform"] summary').click();
      await expect(solutions).not.toHaveAttribute('open', '');
      await page.keyboard.press('Escape');
      await expect(page.locator('header details[data-mega][open]')).toHaveCount(0);
      await solutions.locator('summary').click();
      await item.click();
    }
    await expect(page).toHaveURL(/\/solutions#e-commerce-businesses$/);
  });

  test('API health is up', async ({ request }) => {
    const res = await request.get('/health');
    expect(res.status()).toBe(200);
    expect(await res.json()).toEqual({ status: 'ok', database: true });
  });
});

test('tech stack: category tabs, groups, search and billing filter', async ({ page }) => {
  const problems = watch(page);
  await page.goto('/tech-stacks');
  await page.getByRole('tab', { name: /Payments & shipping/ }).click();
  await expect(page.getByRole('heading', { name: 'Razorpay' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'MongoDB', exact: true })).toBeHidden();
  await page.getByRole('tab', { name: /Payments & shipping/ }).press('ArrowDown');
  await expect(page.getByRole('tab', { name: /Database, cache & queue/ })).toHaveAttribute('aria-selected', 'true');
  await page.getByRole('searchbox', { name: 'Search tools' }).fill('whatsapp');
  await expect(page.getByRole('tab', { name: /All tools/ })).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('heading', { name: /AiSensy/ })).toBeVisible();
  await page.getByRole('button', { name: 'Self-hosted' }).click();
  await expect(page.getByRole('heading', { name: /AiSensy/ })).toBeHidden();
  await expect(page.getByRole('heading', { name: 'OpenWA gateway' })).toBeVisible();
  await page.goto('/tech-stacks#whatsapp');
  await expect(page.getByRole('tab', { name: /Communications/ })).toHaveAttribute('aria-selected', 'true');
  expect(problems).toEqual([]);
});
