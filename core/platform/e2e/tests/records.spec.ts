/**
 * The generic record pages, as a person uses them: a form sent empty says what is missing; then create, edit, search,
 * filter, delete and restore. It works in organization B, which starts empty, so the records of A stay as the page
 * tests expect them.
 */
import { expect, sectionUrl, settled, test } from '../src/fixtures.ts';
import { editable, fill, input, openGroups } from '../src/forms.ts';
import { B, people } from '../src/people.ts';
import { definitionOf, portalIds } from '../src/portals.ts';
import { mustFill, recordValues } from '../src/values.ts';

for (const id of portalIds()) {
  for (const { section, module, title } of editable(definitionOf(id))) {
    test(`${id}/${section.id}: work with ${section.label}`, { tag: `@${id}` }, async ({ stack, signIn }) => {
      const signed = await signIn(people.stranger, { org: B.slug });
      const { page, watch } = signed;
      const noun = module.singular.toLowerCase();
      const dialog = page.getByRole('dialog');
      const save = dialog.getByRole('button', { name: 'Save' });
      const row = (name: string) => page.getByRole('row').filter({ hasText: name });
      await page.goto(sectionUrl(stack, section.id, B.slug));
      await settled(signed);
      const count = async () => (await signed.api.must<{ total: number }>('GET', `/m/${module.id}`)).total;
      const before = await count();

      await test.step('a form without its title is not sent', async () => {
        await page.getByRole('button', { name: `New ${noun}`, exact: true }).click();
        await save.click();
        await expect(input(dialog, title)).toHaveAttribute('aria-invalid', 'true');
        await expect(input(dialog, title)).toHaveAccessibleDescription(/\S/);
        expect(await count()).toBe(before);
      });

      const first = `First ${noun} of the test`;
      const changed = `Changed ${noun} of the test`;
      const values = recordValues(module, 1, new Map(), { owner: people.stranger.email, only: 'required' });
      await test.step('create', async () => {
        await openGroups(dialog);
        for (const field of module.fields.filter((f) => mustFill(module, f))) await fill(dialog, field, field.key === title.key ? first : values[field.key]);
        await save.click();
        await expect(dialog).toBeHidden();
        await expect(page.getByText(`Saved “${first}”.`)).toBeVisible();
        await expect(row(first)).toBeVisible();
      });

      await test.step('edit', async () => {
        await row(first).click();
        await expect(input(dialog, title)).toHaveValue(first);
        await fill(dialog, title, changed);
        await save.click();
        await expect(dialog).toBeHidden();
        await expect(row(changed)).toBeVisible();
        await expect(row(first)).toBeHidden();
      });

      await test.step('search', async () => {
        const search = page.getByRole('textbox', { name: `Search ${module.name}` });
        await search.fill('nothing is called this');
        await expect(row(changed)).toBeHidden();
        await search.fill('Changed');
        await expect(row(changed)).toBeVisible();
        await search.fill('');
      });

      const filter = module.fields.find((f) => f.filter && f.type === 'select' && f.required && f.options!.length > 1);
      if (filter) {
        await test.step(`filter by ${filter.label}`, async () => {
          const menu = page.getByRole('main').getByRole('combobox', { name: filter.label, exact: true });
          const choose = async (label: string) => {
            await menu.click();
            await page.getByRole('option', { name: label, exact: true }).click();
          };
          const mine = filter.options!.find((o) => o.value === values[filter.key])!;
          await choose(filter.options!.find((o) => o !== mine)!.label);
          await expect(row(changed)).toBeHidden();
          await choose(mine.label);
          await expect(row(changed)).toBeVisible();
          await choose('All');
        });
      }

      await test.step('delete and restore', async () => {
        await row(changed).getByRole('button', { name: `Delete ${noun}` }).click();
        await expect(page.getByText(`Deleted “${changed}”.`)).toBeVisible();
        await expect(row(changed)).toBeHidden();
        await page.getByRole('button', { name: 'Show deleted' }).click();
        await row(changed).getByRole('button', { name: `Restore ${noun}` }).click();
        await expect(page.getByText(`Restored “${changed}”.`)).toBeVisible();
        await page.getByRole('button', { name: 'Show deleted' }).click();
        await expect(row(changed)).toBeVisible();
      });
      expect(watch.problems, 'errors in the page').toEqual([]);
    });
  }
}
