/** Works the generic record form the way a person does: by the labels on the screen. */
import { expect, type Locator } from '@playwright/test';
import type { Definition, Field, Module, Section } from './portals.ts';

/** The optional fields of an open form wait in closed groups: open them all. Says how many there were. */
export async function openGroups(dialog: Locator): Promise<number> {
  const closed = dialog.locator('.MuiAccordionSummary-root[aria-expanded="false"]');
  let opened = 0;
  for (; await closed.count(); opened++) await closed.first().click();
  return opened;
}

/** A field's input in an open record form; optional fields say so in their label. */
export const input = (form: Locator, field: Field): Locator =>
  form.getByLabel(new RegExp(`^${field.label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}( \\(optional\\))?\\s*\\*?$`)).first();

export async function fill(form: Locator, field: Field, value: unknown): Promise<void> {
  const at = input(form, field);
  const page = form.page();
  switch (field.type) {
    case 'select':
      await at.click();
      await page.getByRole('option', { name: field.options!.find((o) => o.value === value)!.label, exact: true }).click();
      return;
    case 'multiselect':
      await at.click();
      await page.getByRole('option', { name: field.options!.find((o) => o.value === (value as string[])[0])!.label, exact: true }).click();
      return;
    case 'tags':
      await at.fill((value as string[])[0]!);
      await at.press('Enter');
      return;
    case 'boolean':
      await at.setChecked(value === true);
      return;
    case 'datetime':
      await at.fill(String(value).slice(0, 16));
      return;
    default:
      await at.fill(String(value));
  }
  await expect(at).toHaveValue(String(value));
}

/**
 * The generic record pages a person can fill in without another record or a file: the title is free text they search
 * by (not a phone number, which the server writes in its own way), and no required field links to a record or takes a file.
 */
export function editable(definition: Definition): { section: Section; module: Module; title: Field }[] {
  return definition.sections.flatMap((section) => {
    const module = section.kind === 'module' && !section.admin ? definition.modules.find((m) => m.id === section.module) : undefined;
    const title = module?.fields.find((f) => f.key === module.titleField);
    if (!module || !title || module.writes === 'extension' || title.type !== 'text' || title.pattern || /phone/i.test(title.key) || !title.required || !title.search) return [];
    return module.fields.some((f) => f.required && ['ref', 'file'].includes(f.type)) ? [] : [{ section, module, title }];
  });
}
