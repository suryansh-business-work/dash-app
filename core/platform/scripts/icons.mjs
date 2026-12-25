// Writes docs/icons.html: every portal's launcher icon, light and dark, from ui/src/shell/appIcons.json and the catalog.
//   node scripts/icons.mjs            writes the page
//   node scripts/icons.mjs --check    exit 1 when it is out of date, or a portal has no icon of its own
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const file = join(root, 'docs/icons.html');
const escape = (s) => s.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

/** One icon as an SVG symbol, drawn as `AppIcon` (ui/src/shell/appIcon.tsx) does: `a` and `b` layers, `k` cut-outs. */
export function symbol(id, parts) {
  const paint = ([kind, d, width], colour) => (kind.endsWith('s')
    ? `<path d="${d}" fill="none" stroke="${colour}" stroke-width="${width}" stroke-linecap="round" stroke-linejoin="round"/>`
    : `<path d="${d}" fill="${colour}"${kind === 'b' ? ' fill-opacity=".88"' : ''}/>`);
  let [body, masks, cuts] = ['', '', []];
  const cutOut = () => {
    if (!cuts.length) return;
    const mask = `${id}-m${masks.split('<mask').length}`;
    masks += `<mask id="${mask}" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24"><rect width="24" height="24" fill="#fff"/>${cuts.map((p) => paint(p, '#000')).join('')}</mask>`;
    [body, cuts] = [`<g mask="url(#${mask})">${body}</g>`, []];
  };
  for (const part of parts) {
    if (part[0].startsWith('k')) { cuts.push(part); continue; }
    cutOut();
    body += paint(part, `url(#layer-${part[0][0]})`);
  }
  cutOut();
  return `<symbol id="${id}" viewBox="0 0 24 24">${masks}${body}</symbol>`;
}

/** The page, for the catalog and the icons (`{ gradients, icons }`). */
export function iconsPage(catalog, { gradients, icons }) {
  const groups = catalog.groups.map((g) => ({ name: g.name, apps: catalog.apps.filter((a) => a.group === g.id) }));
  const listed = new Set(catalog.apps.map((a) => a.icon));
  const rest = Object.keys(icons).filter((id) => !listed.has(id)).map((id) => ({ icon: id, name: id === 'superadmin' ? catalog.superadmin.name : id }));
  groups.push({ name: 'Not portals', apps: rest });
  const layer = (id) => `<linearGradient id="layer-${id}" gradientUnits="userSpaceOnUse" x1="3" y1="2" x2="21" y2="22">${gradients[id].map((c, i, all) => `<stop offset="${i / (all.length - 1)}" stop-color="${c}"/>`).join('')}</linearGradient>`;
  const list = (apps) => `<ul>${apps.map((a) => `<li><svg aria-hidden="true"><use href="#${icons[a.icon] ? a.icon : 'generic'}"/></svg>${escape(a.name)}</li>`).join('\n')}</ul>`;
  const side = (name) => `<section class="${name.toLowerCase()}"><h2>${name}</h2>\n${groups.filter((g) => g.apps.length).map((g) => `<h3>${escape(g.name)}</h3>\n${list(g.apps)}`).join('\n')}\n</section>`;
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Icons of the DashApp portals</title>
<!-- Written by node scripts/icons.mjs. Do not edit: change ui/src/shell/appIcons.json. -->
<style>
body { margin: 0; font: 15px/1.4 system-ui, sans-serif; background: #f6f5f8; color: #121016; }
h1, body > p { margin: 24px 24px 0; }
body > p { margin: 8px 24px 24px; }
main { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 420px), 1fr)); }
section { padding: 24px; }
.dark { background: #0d0c10; color: #f3f1f6; }
h2, h3 { margin: 0 0 12px; }
h3 { margin-top: 24px; font-size: 15px; }
ul { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(128px, 1fr)); gap: 8px; }
li { display: grid; justify-items: center; align-content: start; gap: 8px; padding: 16px 8px; border-radius: 12px; text-align: center; background: #fff; }
.dark li { background: #16141a; }
li svg { width: 48px; height: 48px; }
</style>
</head>
<body>
<svg width="0" height="0" style="position:absolute" aria-hidden="true"><defs>${layer('a')}${layer('b')}</defs>
${Object.entries(icons).map(([id, parts]) => symbol(id, parts)).join('\n')}
</svg>
<h1>Icons of the DashApp portals</h1>
<p>As the launcher shows them, light and dark.</p>
<main>
${side('Light')}
${side('Dark')}
</main>
</body>
</html>
`;
}

/** Problems of the icons; `check` also compares the page, else it is written. */
export function icons(check) {
  const read = (path) => JSON.parse(readFileSync(join(root, path), 'utf8'));
  const [catalog, data] = [read('catalog/apps.json'), read('ui/src/shell/appIcons.json')];
  const problems = catalog.apps.filter((a) => !data.icons[a.icon]).map((a) => `${a.id}: icon ${a.icon} is not in ui/src/shell/appIcons.json`);
  const page = iconsPage(catalog, data);
  if (!check) writeFileSync(file, page);
  else if (!existsSync(file) || readFileSync(file, 'utf8') !== page) problems.push('docs/icons.html is out of date: run node scripts/icons.mjs');
  return problems;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const problems = icons(process.argv.includes('--check'));
  if (problems.length) {
    console.error(problems.map((p) => `- ${p}`).join('\n'));
    process.exit(1);
  }
  console.log('Every portal has its icon.');
}
