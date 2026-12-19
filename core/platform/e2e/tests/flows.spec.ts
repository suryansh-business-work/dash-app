/** Longer work through several pages, in organization B (which starts empty), for the portals people live in all day. */
import { expect, sectionUrl, settled, test, type Signed } from '../src/fixtures.ts';
import { B, people } from '../src/people.ts';
import { portalIds } from '../src/portals.ts';
import { PIXEL } from '../src/seed.ts';

const has = (id: string) => portalIds().includes(id);

/** The number beside a name in the stock list. */
const stockOf = ({ page }: Signed, sku: string) =>
  page.getByRole('row').filter({ hasText: sku }).getByRole('cell');

if (has('ecomm')) {
  test('ecomm: sell a product until its stock is gone', { tag: '@ecomm' }, async ({ stack, signIn }) => {
    const signed = await signIn(people.stranger, { org: B.slug });
    const { page, watch, api } = signed;
    const url = (section: string) => sectionUrl(stack, section, B.slug);
    const left = async () => {
      const { items } = await api.must<{ items: { sku: string; stock: number }[] }>('GET', '/shop/stock?q=E2E-MUG');
      return items[0]!.stock;
    };

    await test.step('a product needs a name and a price', async () => {
      await page.goto(`${url('products')}/new`);
      await settled(signed);
      await page.getByRole('button', { name: 'Add the product' }).click();
      await expect(page.getByRole('textbox', { name: /^Name/ }).first()).toHaveAttribute('aria-invalid', 'true');
      await expect(page.getByText('Name is required')).toBeVisible();
      await expect(page.getByRole('textbox', { name: /^Price/ })).toHaveAttribute('aria-invalid', 'true');
    });

    await test.step('it goes on sale with a photo and a category, three in stock', async () => {
      await api.must('POST', '/m/categories', { values: { name: 'Kitchen', slug: 'kitchen' } });
      await page.reload();
      await settled(signed);
      await page.getByRole('textbox', { name: /^Name/ }).first().fill('Blue mug');
      await page.getByRole('combobox', { name: /^Category/ }).click();
      await page.getByRole('option', { name: 'Kitchen' }).click();
      await page.getByRole('group', { name: /^Photos/ }).locator('input[type=file]').setInputFiles({ name: 'mug.png', mimeType: 'image/png', buffer: PIXEL });
      await page.getByRole('combobox', { name: /^Status/ }).click();
      await page.getByRole('option', { name: 'Active', exact: true }).click();
      await page.getByRole('textbox', { name: /^Price/ }).fill('250');
      await page.getByRole('textbox', { name: /^SKU/ }).fill('E2E-MUG');
      await page.getByRole('textbox', { name: 'In stock' }).fill('3');
      await page.getByRole('button', { name: 'Add the product' }).click();
      await expect(page.getByRole('heading', { name: 'Blue mug' })).toBeVisible();
      expect(await left()).toBe(3);
    });

    const order = async (pieces: number) => {
      await page.goto(url('orders'));
      await page.getByRole('button', { name: 'New order' }).click();
      await page.getByRole('combobox', { name: 'Add a product' }).click();
      await page.getByRole('option', { name: /Blue mug/ }).click();
      await page.getByRole('textbox', { name: /^Pieces/ }).fill(String(pieces));
      await page.getByRole('textbox', { name: 'Name', exact: true }).first().fill('Meera Nair');
      await page.getByRole('button', { name: 'Place the order' }).click();
    };

    await test.step('an order takes its pieces out of the stock', async () => {
      await order(2);
      await expect(page.getByText(/^Order .+ was placed\.$/)).toBeVisible();
      await expect(page.getByText('Meera Nair').first()).toBeVisible();
      expect(await left()).toBe(1);
      await page.goto(url('stock'));
      await settled(signed);
      await expect(stockOf(signed, 'E2E-MUG').filter({ hasText: /^1$/ })).toBeVisible();
    });

    await test.step('more than there is cannot be sold', async () => {
      watch.allowed.push(/^answer: POST \/shop\/orders(\/quote)? 4\d\d$/);
      await order(2);
      await expect(page.getByRole('button', { name: 'Place the order' })).toBeVisible();
      await expect(page.getByText('Only 1 in stock.')).toBeVisible();
      expect(await left()).toBe(1);
    });

    await test.step('cancelling the order gives the pieces back', async () => {
      await page.goto(url('orders'));
      await page.getByRole('row').filter({ hasText: 'Meera Nair' }).click();
      await page.getByRole('button', { name: 'Cancel order' }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'Cancel the order' }).click();
      await expect(page.getByRole('dialog')).toBeHidden();
      await expect.poll(left).toBe(3);
    });
    expect(watch.problems, 'errors in the page').toEqual([]);
  });
}

if (has('support')) {
  test('support: open a ticket, answer it, resolve it and open it again', { tag: '@support' }, async ({ stack, signIn }) => {
    const signed = await signIn(people.stranger, { org: B.slug });
    const { page, watch } = signed;
    const dialog = page.getByRole('dialog');
    await page.goto(sectionUrl(stack, 'tickets', B.slug));
    await settled(signed);

    await test.step('a ticket without a subject is not opened', async () => {
      await page.getByRole('button', { name: 'New ticket' }).click();
      await dialog.getByRole('button', { name: 'Open ticket' }).click();
      await expect(dialog.getByLabel('Subject')).toHaveAttribute('aria-invalid', 'true');
    });

    await test.step('open it', async () => {
      await dialog.getByLabel('Subject').fill('The blue mug arrived broken');
      await dialog.getByLabel('Customer name').fill('Meera Nair');
      await dialog.getByLabel('Customer email').fill('meera@customer.test');
      await dialog.getByRole('textbox', { name: 'Message' }).fill('It was in two pieces when I opened the box.');
      await dialog.getByRole('button', { name: 'Open ticket' }).click();
      await expect(page.getByRole('heading', { name: /The blue mug arrived broken/ })).toBeVisible();
    });

    await test.step('an empty answer is not sent, a note stays with the team', async () => {
      await page.getByRole('button', { name: 'Send reply' }).click();
      await expect(page.getByRole('textbox', { name: 'Reply' })).toHaveAttribute('aria-invalid', 'true');
      await page.getByRole('textbox', { name: 'Reply' }).fill('We are sending a new one today.');
      await page.getByRole('button', { name: 'Send reply' }).click();
      await expect(page.getByRole('textbox', { name: 'Reply' })).toHaveText('');
      await expect(page.getByText('We are sending a new one today.')).toBeVisible();
      await page.getByRole('button', { name: 'Internal note' }).click();
      await expect(page.getByText('Only your team sees notes.')).toBeVisible();
      await page.getByRole('textbox', { name: 'Note' }).fill('Check the packing of this batch.');
      await page.getByRole('button', { name: 'Add note' }).click();
      await expect(page.getByText('Check the packing of this batch.')).toBeVisible();
    });

    await test.step('resolve it, then open it again', async () => {
      await page.getByRole('combobox', { name: 'Status' }).click();
      await page.getByRole('option', { name: 'Resolved', exact: true }).click();
      await expect(page.getByRole('button', { name: 'Record rating' })).toBeVisible();
      await page.getByRole('button', { name: 'Reopen' }).click();
      await dialog.getByRole('textbox').first().fill('The new one is broken too.');
      await dialog.getByRole('button', { name: 'Reopen' }).click();
      await expect(dialog).toBeHidden();
      await expect(page.getByRole('button', { name: 'Record rating' })).toBeHidden();
    });

    await test.step('the list finds it by its customer', async () => {
      await page.getByRole('button', { name: 'All tickets' }).click();
      const row = page.getByRole('row').filter({ hasText: 'The blue mug arrived broken' });
      await expect(row).toBeVisible();
      await page.getByPlaceholder('Subject, customer or email').fill('nobody@customer.test');
      await expect(row).toBeHidden();
      await page.getByPlaceholder('Subject, customer or email').fill('meera@customer.test');
      await expect(row).toBeVisible();
    });
    expect(watch.problems, 'errors in the page').toEqual([]);
  });
}

if (has('crm')) {
  test('crm: a lead from its first word to a lost deal', { tag: '@crm' }, async ({ stack, signIn }) => {
    const signed = await signIn(people.stranger, { org: B.slug });
    const { page, watch } = signed;
    await page.goto(sectionUrl(stack, 'leads', B.slug));
    await settled(signed);

    await test.step('a lead needs a name and a category', async () => {
      // The empty list offers the same button once more.
      await page.getByRole('button', { name: 'New lead' }).first().click();
      await page.getByRole('button', { name: 'Save', exact: true }).first().click();
      await expect(page.getByRole('textbox', { name: 'Lead name' })).toHaveAttribute('aria-invalid', 'true');
      await expect(page.getByRole('combobox', { name: 'Category' })).toHaveAttribute('aria-invalid', 'true');
    });

    await test.step('save it', async () => {
      await page.getByRole('textbox', { name: 'Lead name' }).fill('Riverside Cafe');
      await page.getByRole('combobox', { name: 'Category' }).click();
      await page.getByRole('option').first().click();
      await page.getByRole('button', { name: 'Save', exact: true }).first().click();
      await expect(page.getByRole('heading', { name: 'Riverside Cafe' }).first()).toBeVisible();
    });

    const column = (name: string) => page.getByRole('listitem', { name, exact: true });
    await test.step('move it along the pipeline', async () => {
      await page.goto(sectionUrl(stack, 'pipeline', B.slug));
      await settled(signed);
      const card = page.getByRole('link', { name: 'Riverside Cafe' });
      await expect(card).toBeVisible();
      await page.getByRole('combobox', { name: 'Move to' }).click();
      const next = page.getByRole('option').filter({ hasNotText: /lost|won/i }).and(page.locator(':not([aria-disabled="true"])')).first();
      const name = (await next.textContent())!;
      await next.click();
      await expect(column(name).getByRole('link', { name: 'Riverside Cafe' })).toBeVisible();
    });

    await test.step('lose it, and say why', async () => {
      await page.getByRole('combobox', { name: 'Move to' }).click();
      await page.getByRole('option', { name: /lost/i }).first().click();
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('combobox', { name: 'Reason (optional)' }).click();
      await page.getByRole('option').nth(1).click();
      await dialog.getByRole('button', { name: 'Move' }).click();
      await expect(page.getByText(/^Riverside Cafe moved to /)).toBeVisible();
      await expect(dialog).toBeHidden();
      await expect(page.getByRole('link', { name: 'Riverside Cafe' })).toHaveCount(1);
    });
    expect(watch.problems, 'errors in the page').toEqual([]);
  });
}
