// Regression tests on the built site (run `npm run build` first). Each check guards a defect or a standard.
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';
import { describe, expect, it } from 'vitest';
import { toolLines } from '../../src/data/pricing';
import { RATES } from '../../src/scripts/currency';
import { ESTIMATE_NOTE } from '../../src/scripts/pricing';

const dist = join(import.meta.dirname, '../../dist');
const publicPages = [
  'index.html', 'ai.html', 'platform.html', 'mvp-development.html', 'market-validation.html', 'tech-stacks.html', 'solutions.html',
  'pricing.html', 'about.html', 'contact.html', 'build-your-mvp.html', 'privacy.html',
];
const pages = [...publicPages, '404.html'];
const read = (f: string) => readFileSync(join(dist, f), 'utf8');
type Node = { '@type': string };
const graph = (html: string): Node[] =>
  JSON.parse(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/.exec(html)?.[1] ?? '{}')['@graph'] ?? [];

describe('built site', () => {
  it('exists', () => {
    expect(existsSync(dist), 'run npm run build before the regression tests').toBe(true);
  });

  // 2026-12-11: Astro inlined the contact-form script, which the production CSP (script-src 'self') blocks.
  it.each(pages)('%s has no inline executable scripts', (page) => {
    const scripts = [...read(page).matchAll(/<script([^>]*)>([\s\S]*?)<\/script>/g)];
    for (const [, attrs, body] of scripts) {
      const isData = /type="application\/ld\+json"/.test(attrs ?? '');
      const isExternal = /\ssrc="/.test(attrs ?? '');
      expect(isData || (isExternal && body?.trim() === ''), `inline script in ${page}: ${attrs}`).toBe(true);
    }
  });

  it.each(pages)('%s has lang, title, description, canonical and viewport', (page) => {
    const html = read(page);
    expect(html).toMatch(/<html lang="en"[\s>]/);
    expect(html).toMatch(/<title>[^<]{5,}<\/title>/);
    expect(html).toMatch(/<meta name="description" content="[^"]{20,}"/);
    expect(html).toMatch(/<link rel="canonical" href="https:\/\/dashapp\.cloud/);
    expect(html).toMatch(/<meta name="viewport"/);
  });

  it.each(pages)('%s has one h1, Open Graph tags and an Organization in its structured data', (page) => {
    const html = read(page);
    expect(html.match(/<h1[\s>]/g)).toHaveLength(1);
    expect(html).toMatch(/<meta property="og:title" content="[^"]+"/);
    expect(html).toMatch(/<meta property="og:image" content="https:\/\/dashapp\.cloud\/og\.png"/);
    expect(graph(html).map((n) => n['@type'])).toContain('Organization');
  });

  it('only the 404 page is noindex', () => {
    expect(read('404.html')).toContain('name="robots" content="noindex"');
    for (const page of publicPages) expect(read(page), page).not.toContain('noindex');
  });

  it('the Open Graph image exists at 1200x630', () => {
    const png = readFileSync(join(dist, 'og.png'));
    expect(png.readUInt32BE(16)).toBe(1200);
    expect(png.readUInt32BE(20)).toBe(630);
  });

  it('the contact page has the contact form fields and the spam trap', () => {
    const html = read('contact.html');
    for (const f of ['name', 'email', 'company', 'message']) expect(html).toMatch(new RegExp(`<label for="cf-${f}"`));
    expect(html).toMatch(/<input[^>]*name="website"/);
  });

  it('the pricing page has both calculators, every tool line and the meeting form', () => {
    const html = read('pricing.html');
    expect(html).toContain('data-planner');
    expect(html).toMatch(/role="tab"[^>]*id="pt-tools"|id="pt-tools"[^>]*role="tab"/);
    expect(html).toMatch(/role="tab"[^>]*id="pt-build"|id="pt-build"[^>]*role="tab"/);
    for (const line of toolLines) {
      expect(html).toContain(`data-line="${line.id}"`);
      // Every provider is linked to its own pricing page, opened safely in a new tab.
      for (const v of line.vendors) expect(html).toContain(`<a href="${v.url}" target="_blank" rel="noopener noreferrer"`);
    }
    expect(html).toContain('US$99, paid up front, renews yearly');
    expect(html).toContain('US$25 one time');
    // The first paint shows the preset estimate in US dollars; every currency in the snapshot can be picked.
    expect(html).toMatch(/\$\d/);
    expect(html).toMatch(/<option value="USD" selected/);
    expect(html.match(/<select[^>]*name="currency"[\s\S]*?<\/select>/)?.[0].match(/<option /g)).toHaveLength(Object.keys(RATES).length);
    // Marked as a reference, not a final price, with the 20-30% margin, wherever the totals are.
    expect(html.split(ESTIMATE_NOTE).length - 1).toBeGreaterThanOrEqual(2);
    expect(html).toContain('id="booking-form"');
    expect(html).toContain('id="book"');
    expect(html).toContain('id="bk-slot"');
    expect(html).toMatch(/<input[^>]*name="website"/);
  });

  it('the MVP builder has seven steps and the launch time of each platform', () => {
    const html = read('build-your-mvp.html');
    expect(html.match(/\sdata-step="/g)).toHaveLength(7);
    for (const t of ['30 days + 1 day', '30 days + Apple review', '30 days + Google Play review']) expect(html).toContain(t);
  });

  it('the MVP development page carries FAQPage, Service and breadcrumb data', () => {
    const types = graph(read('mvp-development.html')).map((n) => n['@type']);
    expect(types).toEqual(expect.arrayContaining(['FAQPage', 'Service', 'BreadcrumbList']));
  });

  // 2026-12-19: the build takes 30 days. Old copy and the share image still promised a week.
  it.each(pages)('%s never promises a build in a week', (page) => {
    expect(read(page)).not.toMatch(/\b(7|seven) (working )?days\b|in (just )?(a|one) week\b/i);
  });

  it('the home page and /ai say what agents do, what people approve and that the demo is an example', async () => {
    const { AI_FAQ, DEMOS, GUARDRAILS } = await import('../../src/data/ai');
    for (const page of ['index.html', 'ai.html']) {
      const html = read(page);
      for (const d of DEMOS) expect(html, page).toContain(`id="ag-${d.id}"`);
      expect(html).toContain('Illustrative example');
      expect(html).toContain('href="/ai"');
    }
    const ai = read('ai.html');
    for (const [title] of GUARDRAILS) expect(ai).toContain(title);
    expect(graph(ai).map((n) => n['@type'])).toContain('FAQPage');
    expect(ai.match(/<details class="reveal"/g)).toHaveLength(AI_FAQ.length);
  });

  // The home films: each with its captions track and an SRT download, and every file shipped.
  it('the home page ships every film with its captions', async () => {
    const { VIDEOS } = await import('../../src/data/videos');
    const html = read('index.html');
    for (const video of VIDEOS) {
      expect(html).toContain(`<track kind="captions" srclang="en" label="English" src="/media/${video.file}.vtt"`);
      expect(html).toContain(`href="/media/${video.file}.srt"`);
      for (const extension of ['mp4', 'jpg', 'vtt', 'srt']) {
        expect(existsSync(join(dist, 'media', `${video.file}.${extension}`)), `${video.file}.${extension}`).toBe(true);
      }
    }
  });

  it('sitemap lists every public page and robots points to it', () => {
    const sitemaps = readdirSync(dist).filter((f) => f.startsWith('sitemap-') && f !== 'sitemap-index.xml');
    const xml = sitemaps.map(read).join('');
    for (const page of publicPages) {
      const path = page === 'index.html' ? '' : page.replace('.html', '');
      expect(xml).toContain(`<loc>https://dashapp.cloud/${path}</loc>`);
    }
    expect(xml).not.toContain('404');
    expect(read('robots.txt')).toContain('Sitemap: https://dashapp.cloud/sitemap-index.xml');
  });

  // standards/UI_UX.md: every corner radius is 4px or less.
  it('no stylesheet uses a radius above 4px', () => {
    const css = readdirSync(join(dist, '_astro')).filter((f) => f.endsWith('.css')).map((f) => read(join('_astro', f))).join('\n');
    const radii = [...css.matchAll(/border-radius:\s*([0-9.]+)px/g)].map((m) => Number(m[1]));
    expect(radii.every((r) => r <= 4), `radii: ${radii.join(', ')}`).toBe(true);
    expect(css).toContain('--radius-md:4px');
  });

  // The page script must stay small: only the site's own interaction code. three.js (the home build floor) is a
  // chunk main.ts imports on demand, so it never appears as an entry script.
  it.each(pages)('%s loads boot.js and keeps its module scripts small', (page) => {
    const html = read(page);
    expect(html).toContain('src="/boot.js"');
    expect(existsSync(join(dist, 'boot.js'))).toBe(true);
    const entries = [...html.matchAll(/<script[^>]*type="module"[^>]*src="([^"]+)"/g)].map((m) => m[1] ?? '');
    expect(entries.length).toBeGreaterThan(0);
    for (const src of entries) {
      expect(gzipSync(readFileSync(join(dist, src))).length, `${src} gzip bytes`).toBeLessThan(12_000);
    }
  });

  it('self-hosts the body font (CSP allows only same-origin fonts)', () => {
    const files = readdirSync(join(dist, '_astro'));
    expect(files.some((f) => /inter.*\.woff2$/i.test(f))).toBe(true);
    const css = files.filter((f) => f.endsWith('.css')).map((f) => read(join('_astro', f))).join('\n');
    expect(css).not.toMatch(/url\(\s*["']?https?:/);
  });

  // 2026-12-12: the home build floor. Its bays are HTML first (reduced motion, no WebGL, screen readers), and the
  // three.js chunk must stay out of every page's entry scripts.
  it('the home page lists all sixteen bays and loads three.js only on demand', () => {
    const html = read('index.html');
    expect(html.match(/class="bay"/g)?.length).toBe(16);
    const entries = [...html.matchAll(/<script[^>]*type="module"[^>]*src="([^"]+)"/g)].map((m) => read(m[1] ?? ''));
    expect(entries.some((js) => js.includes('WebGLRenderer'))).toBe(false);
    const chunks = readdirSync(join(dist, '_astro')).filter((f) => f.endsWith('.js'));
    expect(chunks.some((f) => read(join('_astro', f)).includes('WebGLRenderer'))).toBe(true);
  });
});

// 2026-12-12: /technology and the tool stack became one page, /tech-stacks.
describe('tech stack page', () => {
  // The CSP allows only same-origin images, so a logo is inline SVG or a file under /logos, never a remote <img>.
  it('lists every category with a tab, a "many more" tile and inline logos', async () => {
    const { categories, toolCount } = await import('../../src/data/tech-stack');
    const html = read('tech-stacks.html');
    for (const c of categories) {
      expect(html).toContain(`data-cat="${c.id}"`);
      expect(html).toContain(`data-panel="${c.id}"`);
      for (const g of c.groups ?? []) expect(html).toContain(`id="${g.id}"`);
    }
    expect(html.match(/data-tool[\s>]/g)).toHaveLength(toolCount);
    expect(html.match(/data-tool[^>]*>\s*<span class="tool-logo/g)).toHaveLength(toolCount);
    expect(html.match(/class="ts-more"/g)).toHaveLength(categories.length);
    expect(html).not.toMatch(/<img[^>]+src="https?:/);
    expect(html.match(/<h1[\s>]/g)).toHaveLength(1);
  });

  it("gives every tool a real logo, and every logo file is shipped and safe", async () => {
    const { categories } = await import("../../src/data/tech-stack");
    for (const t of categories.flatMap((c) => c.tools)) {
      expect(t.icon ?? t.logo, `${t.name} has no logo`).toBeTruthy();
      if (!t.logo) continue;
      expect(existsSync(join(dist, "logos", t.logo)), t.logo).toBe(true);
      if (t.logo.endsWith(".svg")) expect(read(join("logos", t.logo))).not.toMatch(/<script|\son\w+=|<foreignObject|href="(https?:|\/\/)/i);
    }
    expect(read("tech-stacks.html")).not.toContain("is-mono");
  });

  it('no page links to the old /technology or /stack pages', () => {
    for (const f of readdirSync(dist).filter((n) => n.endsWith('.html'))) {
      expect(read(f), f).not.toMatch(/href="\/(technology|stack)[#"]/);
    }
    expect(existsSync(join(dist, 'technology.html'))).toBe(false);
  });
});
