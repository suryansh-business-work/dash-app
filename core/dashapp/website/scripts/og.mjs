// Draws public/og.png (1200 x 630), the picture shown when a link to the site is shared.
// Run `npm run og` after changing the headline and commit the result. Needs the Playwright browser
// (`npx playwright install chromium`).
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from '@playwright/test';
import { VIEW_H, VIEW_W, barRects, cloudCells, rectsPath } from '../src/data/brand.ts';

const at = (path) => new URL(path, import.meta.url);
const font = await readFile(at('../node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2'), 'base64');

const html = `<!doctype html><meta charset="utf-8"><style>
  @font-face { font-family: Inter; src: url(data:font/woff2;base64,${font}) format('woff2'); font-weight: 100 900; }
  * { box-sizing: border-box; margin: 0; }
  body {
    width: 1200px; height: 630px; padding: 72px 80px; display: flex; flex-direction: column; overflow: hidden;
    font-family: Inter; color: #f3f1f6; background-color: #0d0c10;
    background-image: linear-gradient(rgb(255 255 255 / 0.035) 1px, transparent 1px), linear-gradient(90deg, rgb(255 255 255 / 0.035) 1px, transparent 1px);
    background-size: 56px 56px;
  }
  .brand { display: flex; align-items: center; gap: 18px; font-size: 30px; font-weight: 700; letter-spacing: -0.03em; }
  .brand span { color: #aaa5b3; font-weight: 400; } .brand b { color: #ff4d7d; }
  p { margin-top: auto; font-size: 26px; color: #aaa5b3; }
  h1 { margin-top: 16px; font-size: 84px; line-height: 1.04; letter-spacing: -0.045em; font-weight: 650; }
  ul { display: flex; gap: 40px; margin-top: 44px; padding: 0; list-style: none; font-size: 26px; font-weight: 600; }
  li { padding-left: 16px; border-left: 4px solid #b49cff; } li + li { border-color: #ff4d7d; } li:last-child { border-color: #6ce9a6; }
</style>
<div class="brand">
  <svg viewBox="0 0 ${VIEW_W} ${VIEW_H}" width="98" height="40" shape-rendering="crispEdges"><path fill="#f3f1f6" d="${rectsPath(cloudCells())}"/><path fill="#ff4d7d" d="${rectsPath(barRects())}"/></svg>
  <div>dashapp<b>.</b><span>cloud</span></div>
</div>
<p>AI-native software company</p>
<h1>AI agents build your app.<br>Then they help you run it.</h1>
<ul><li>Agents do the work</li><li>People approve it</li><li>Built in 30 days</li></ul>`;

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
await page.setContent(html);
await page.evaluate(() => document.fonts.ready);
await page.screenshot({ path: fileURLToPath(at('../public/og.png')) });
await browser.close();
