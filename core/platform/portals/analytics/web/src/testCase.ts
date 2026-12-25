/** A test case out of a visit: the steps to repeat it, up to its last problem, and a draft of an automated test. */
import type { EventItem, SessionItem } from './api.ts';
import { describeEvent } from './format.ts';

/** How surely a step can be repeated: its element or screen is known by id, only by its words, or not at all. */
export type Sure = 'exact' | 'words' | 'unknown';
export type TestStep = { text: string; code: string; sure: Sure };
export type TestCase = { steps: TestStep[]; problem: string; exact: number; script: string | null };

const PROBLEMS: Record<string, string> = {
  app_crash: 'The app crashed', render_error: 'The page broke while it was drawn', network_failure: 'A request to the server failed',
  rage_click: 'Clicked the same place again and again', dead_click: 'A click did nothing', excessive_back: 'Went back again and again',
};
const WORTH: Record<Sure, number> = { exact: 1, words: 0.7, unknown: 0 };
const WEB = ['web', 'mweb', ''];

// Names come from the tracked page: as JSON text they stay words, never code.
const q = (s: string) => JSON.stringify(s);
const flat = (s: string) => s.replaceAll(/\s+/g, ' ');

/** Where on the page a click went, as the tracker names it: `data-track` or the id, else the words on it. */
function click(e: EventItem): Pick<TestStep, 'code' | 'sure'> {
  if (e.elementId) {
    const id = q(e.elementId);
    return { code: `await page.locator(${q(`[data-track=${id}], [id=${id}]`)}).first().click();`, sure: 'exact' };
  }
  if (e.elementName) {
    const role = e.elementType === 'a' ? 'link' : e.elementType;
    const code = role === 'link' || role === 'button' ? `page.getByRole(${q(role)}, { name: ${q(e.elementName)} })` : `page.getByText(${q(e.elementName)})`;
    return { code: `await ${code}.first().click();`, sure: 'words' };
  }
  return { code: '// TODO: a click on an element without an id or a name', sure: 'unknown' };
}

function stepOf(e: EventItem, first: boolean, landing: string): TestStep {
  const problem = PROBLEMS[e.name];
  const where = e.screenName ? ` on ${e.screenName}` : '';
  const text = flat(problem ? `${problem}${where}` : describeEvent(e));
  if (e.name === 'element_click') return { text, ...click(e) };
  if (e.name === 'screen_view' && first) {
    return landing ? { text: `Open ${flat(landing)}`, code: `await page.goto(${q(landing)});`, sure: 'exact' } : { text, code: `await page.goto('/'); // TODO: the address of ${flat(e.screenName || 'the first screen')}`, sure: 'unknown' };
  }
  // Later screens follow from the clicks; the note says where the visit was.
  return { text, code: `// ${text}`, sure: problem || e.screenName ? 'exact' : 'unknown' };
}

/** The visit as a test case; an app that is no web page gets its steps without a script. */
export function testCaseOf(session: SessionItem, events: readonly EventItem[]): TestCase {
  const end = events.findLastIndex((e) => PROBLEMS[e.name]);
  const told = (end < 0 ? events : events.slice(0, end + 1)).filter((e, i, all) => {
    const before = all[i - 1];
    if (e.name === 'component_view' || e.name === 'app_background') return false;
    return !(e.name === 'screen_view' && before?.name === 'screen_view' && before.screenName === e.screenName);
  });
  const steps = told.map((e, i) => stepOf(e, i === 0, session.landing));
  const problem = end < 0 ? '' : steps.at(-1)!.text;
  const exact = steps.length ? Math.round((steps.reduce((sum, s) => sum + WORTH[s.sure], 0) / steps.length) * 100) : 0;
  const script = WEB.includes(session.platform) && steps.length ? [
    "import { expect, test } from '@playwright/test';", '',
    '// A draft from a recorded visit. Set baseURL to the site, fill in the TODO lines and check each step.',
    '// What a person typed is never recorded: add it where a form needs it.',
    `test(${q(problem || 'A recorded visit')}, async ({ page }) => {`,
    '  const errors: string[] = [];', "  page.on('pageerror', (e) => errors.push(e.message));", '',
    ...steps.map((s) => `  ${s.code}`), '', '  expect(errors).toEqual([]);', '});', '',
  ].join('\n') : null;
  return { steps, problem, exact, script };
}

/** The steps as plain text, for a ticket. */
export const stepsText = (c: TestCase): string => [...c.steps.map((s, i) => `${i + 1}. ${s.text}`), ...(c.problem ? ['', `What went wrong: ${c.problem}`] : [])].join('\n');
