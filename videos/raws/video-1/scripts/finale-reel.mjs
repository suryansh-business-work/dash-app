// The 9:16 finale is the landscape composition with a taller stage, so there is only one source to edit.
import {copyFileSync, mkdirSync, readFileSync, writeFileSync} from 'node:fs';

const from = 'hyperframes/finale';
const to = 'hyperframes/finale-reel';
mkdirSync(to, {recursive: true});
for (const file of ['gsap.min.js', 'inter.woff2', 'hyperframes.json']) copyFileSync(`${from}/${file}`, `${to}/${file}`);
writeFileSync(`${to}/index.html`, readFileSync(`${from}/index.html`, 'utf8')
  .replace('width=1920, height=1080', 'width=1080, height=1920')
  .replace('data-width="1920" data-height="1080"', 'data-width="1080" data-height="1920" class="reel"')
  .replace('html, body { width: 1920px; height: 1080px;', 'html, body { width: 1080px; height: 1920px;')
  .replace('<canvas id="stage" width="1920" height="1080">', '<canvas id="stage" width="1080" height="1920">'));
