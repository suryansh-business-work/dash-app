import { describe, expect, it } from 'vitest';
import type { EventItem, SessionItem } from './api.ts';
import { event, unknownOrigin } from './fixtures.ts';
import { stepsText, testCaseOf } from './testCase.ts';

const ev = (name: string, over: Partial<EventItem> = {}) => event({ name, screenName: '', ...over });
const session = (over: Partial<SessionItem> = {}) => ({ ...unknownOrigin, platform: 'web', landing: '/shop', ...over }) as SessionItem;

describe('testCaseOf', () => {
  it('ends at the last problem and says how each step is found', () => {
    const c = testCaseOf(session(), [
      ev('screen_view', { screenName: 'Shop' }), ev('screen_view', { screenName: 'Shop' }), ev('component_view'),
      ev('element_click', { elementId: 'buy"now', elementName: 'Buy', screenName: 'Shop' }), ev('element_click', { elementName: 'Cart', elementType: 'a' }),
      ev('element_click', { elementName: 'Pay', elementType: 'button' }), ev('element_click', { elementName: 'Terms\nof use', elementType: 'span' }), ev('element_click'),
      ev('screen_view', { screenName: 'Pay\n}); evil()', previousScreen: 'Cart' }), ev('screen_view'), ev('network_failure', { screenName: 'Pay' }), ev('app_background'), ev('screen_view', { screenName: 'Home' }),
    ]);
    expect(c.steps.map((s) => s.sure)).toEqual(['exact', 'exact', 'words', 'words', 'words', 'unknown', 'exact', 'unknown', 'exact']);
    expect(c.exact).toBe(68);
    expect(c.problem).toBe('A request to the server failed on Pay');
    expect(c.script).toContain('await page.goto("/shop");');
    expect(c.script).toContain(String.raw`page.locator("[data-track=\"buy\\\"now\"], [id=\"buy\\\"now\"]")`);
    expect(c.script).toContain('page.getByRole("link", { name: "Cart" })');
    expect(c.script).toContain('page.getByRole("button", { name: "Pay" })');
    expect(c.script).toContain(String.raw`page.getByText("Terms\nof use")`);
    // A name of the tracked page never leaves its line.
    expect(c.script).toContain('// Opened Pay }); evil() from Cart');
    expect(stepsText(c)).toMatch(/^1\. Open \/shop\n2\. Clicked Buy on Shop\n[\s\S]*What went wrong: A request to the server failed on Pay$/);
  });

  it('keeps every step of a visit without a problem, and leaves out what it does not know', () => {
    const c = testCaseOf(session({ landing: '' }), [ev('screen_view', { screenName: 'Home' }), ev('sign_up')]);
    expect(c).toMatchObject({ problem: '', exact: 0 });
    expect(c.script).toContain("await page.goto('/'); // TODO: the address of Home");
    expect(c.script).toContain('test("A recorded visit"');
    expect(stepsText(c)).toBe('1. Opened Home\n2. sign up');
    expect(testCaseOf(session({ landing: '' }), [ev('screen_view')]).script).toContain('the address of the first screen');
  });

  it('writes no script for an app, and none without steps', () => {
    expect(testCaseOf(session({ platform: 'ios' }), [ev('app_crash')])).toMatchObject({ script: null, problem: 'The app crashed', exact: 100 });
    expect(testCaseOf(session(), [])).toEqual({ steps: [], problem: '', exact: 0, script: null });
  });
});
