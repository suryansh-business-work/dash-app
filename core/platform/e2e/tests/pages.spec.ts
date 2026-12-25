/** Every page of every portal, from its `portal.json`: it loads without an error and passes the accessibility audit. */
import type { Locator } from '@playwright/test';
import { audit, INNER_VIEWS, readable, type Finding } from '../src/audit.ts';
import { expect, sectionUrl, settled, test, viewer, type Signed, type Stack } from '../src/fixtures.ts';
import { definitionOf, portalIds, type Module, type Section } from '../src/portals.ts';

async function openSection(stack: Stack, signed: Signed, section: Section) {
  await signed.page.goto(sectionUrl(stack, section.id));
  const heading = signed.page.locator('main h1');
  // The first page of a portal also starts its app: give a busy machine time for it.
  await expect(heading.first()).toBeVisible({ timeout: 30_000 });
  await expect(heading).toHaveCount(1);
  expect(await signed.page.title()).toContain(section.kind === 'overview' ? stack.definition.name : section.label);
  await settled(signed);
}

/** The optional fields of an open form wait in closed groups: open them all, so that they are looked at too. */
async function openGroups(dialog: Locator): Promise<number> {
  const closed = dialog.locator('.MuiAccordionSummary-root[aria-expanded="false"]');
  let opened = 0;
  for (; await closed.count(); opened++) await closed.first().click();
  return opened;
}

/** A generic module page: the form for a new record, and the first record. */
async function moduleStates(signed: Signed, section: Section, module: Module): Promise<Finding[]> {
  const { page } = signed;
  const findings: Finding[] = [];
  const dialog = page.getByRole('dialog');
  const create = page.getByRole('button', { name: `New ${module.singular.toLowerCase()}`, exact: true });
  // Records that only the portal's own actions write have no "New" here.
  await expect(create).toHaveCount(module.writes === 'extension' ? 0 : 1);
  if (module.writes !== 'extension') {
    await create.click();
    await expect(dialog).toBeVisible();
    findings.push(...await audit(signed, `${section.id}: new`));
    if (await openGroups(dialog)) findings.push(...await audit(signed, `${section.id}: new, all fields`, INNER_VIEWS));
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  }
  await page.getByRole('table').locator('tbody tr[tabindex="0"]').first().press('Enter');
  await expect(dialog).toBeVisible();
  findings.push(...await audit(signed, `${section.id}: record`));
  return findings;
}

const CREATE = /^(New|Add|Create|Write|Upload|Invite|Connect)\b/;
const TABS = 8;

/** A page of the portal's own: its tabs, the form behind its first "New ..." button, and the first record of its list. */
async function ownStates(stack: Stack, signed: Signed, section: Section): Promise<Finding[]> {
  const { page } = signed;
  const main = page.locator('main');
  const findings: Finding[] = [];
  const look = async (what: string) => {
    await settled(signed);
    findings.push(...await audit(signed, `${section.id}: ${what}`, INNER_VIEWS));
  };
  /** Whether the last key opened something: a dialog or drawer, or another page. */
  const opened = async (from: string) => {
    const dialog = page.getByRole('dialog').first();
    await expect.poll(async () => page.url() !== from || await dialog.isVisible(), { timeout: 3000 }).toBe(true).catch(() => undefined);
    return page.url() !== from || dialog.isVisible();
  };

  const names = await main.getByRole('tab').evaluateAll((tabs) => tabs.filter((t) => t.getAttribute('aria-selected') !== 'true' && !t.matches(':disabled')).map((t) => t.textContent ?? ''));
  for (const name of names.slice(0, TABS)) {
    const tab = main.getByRole('tab').filter({ hasText: name }).first();
    if (!await tab.isVisible()) continue;
    await tab.click();
    await look(`tab ${name}`);
  }
  if (names.length) await openSection(stack, signed, section);

  // A link that leaves for another portal ("Connect a calendar", in Integrations) opens nothing of this one.
  const create = main.getByRole('button', { name: CREATE }).or(main.getByRole('link', { name: CREATE }).and(page.locator('a[href^="/"]'))).first();
  if (await create.isVisible() && await create.isEnabled()) {
    const from = page.url();
    await create.press('Enter');
    if (await opened(from)) {
      await look('new');
      if (await openGroups(page.getByRole('dialog').first())) await look('new, all fields');
      await openSection(stack, signed, section);
    }
  }

  const row = main.locator(`tbody tr[tabindex="0"], a[href*="/${section.id}/"], a[href*="/${section.id}?"]`).first();
  if (await row.isVisible()) {
    const from = page.url();
    await row.press('Enter');
    if (await opened(from)) await look('record');
  }
  return findings;
}

for (const id of portalIds()) {
  test(`${id}: takes the sample records`, { tag: `@${id}` }, ({ stack }) => {
    expect(stack.refused, 'give these a fitting value in SPECIAL, src/values.ts').toEqual([]);
  });

  for (const section of definitionOf(id).sections) {
    test(`${id}/${section.id}: ${section.label}`, { tag: `@${id}` }, async ({ stack, signIn }) => {
      test.setTimeout(180_000);
      const signed = await signIn(viewer(section));
      await openSection(stack, signed, section);
      const findings = await audit(signed, section.id);
      const module = stack.definition.modules.find((m) => m.id === section.module);
      if (section.kind === 'module' && module) findings.push(...await moduleStates(signed, section, module));
      if (section.kind === 'custom' || section.kind === 'overview') findings.push(...await ownStates(stack, signed, section));
      expect.soft(signed.watch.problems, 'errors in the page').toEqual([]);
      expect(readable(findings), 'accessibility').toEqual([]);
    });
  }
}
