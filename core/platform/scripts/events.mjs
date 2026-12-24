// Writes docs/events.md: which events every portal and worker sends and hears.
//   node scripts/events.mjs            writes the file
//   node scripts/events.mjs --check    exit 1 when it is out of date, or when somebody hears an event nobody sends
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { checkEvents, eventsPage, readPortals } from './lib/events.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
const file = join(root, 'docs/events.md');

/** Problems of the catalogue; `check` also compares the file, else it is written. */
export function events(check) {
  const { parts, problems } = readPortals(root);
  const page = eventsPage(parts);
  if (!check) writeFileSync(file, page);
  else if (!existsSync(file) || readFileSync(file, 'utf8') !== page) problems.push('docs/events.md is out of date: run node scripts/events.mjs');
  return [...problems, ...checkEvents(parts)];
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const problems = events(process.argv.includes('--check'));
  if (problems.length) {
    console.error(problems.map((p) => `- ${p}`).join('\n'));
    process.exit(1);
  }
  console.log('Every event somebody hears is sent.');
}
