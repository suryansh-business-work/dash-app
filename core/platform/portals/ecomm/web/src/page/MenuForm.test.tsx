import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { click, open, SHOP, type } from '../test/fixtures.tsx';
import type { Menus } from './MenuForm.tsx';
import { ShopPage } from './ShopPage.tsx';

const MENUS = `${SHOP}/menus`;
const menus = (change: Partial<Menus> = {}): Menus => ({ version: 0, header: [], footer: [], by: '', at: '', ...change });
const full = menus({ version: 2, by: 'asha@acme.com', at: '2026-12-19T10:00:00Z', header: [{ label: 'Sale', link: '/deals' }], footer: [{ title: 'Help', links: [{ label: 'Blog', link: 'https://blog.example' }] }] });
const show = (data: unknown, role: 'admin' | 'member' = 'admin') => {
  const api = mockApi({ [`GET ${MENUS}`]: data, [`GET ${SHOP}/places`]: [{ link: '/deals', label: 'Deals' }] });
  open(<ShopPage title="First page" />, '/o/acme/shop-page?selectedtab=menu', role);
  return api;
};
const list = (name: string) => screen.findByRole('group', { name });

test('links are added, checked and saved', async () => {
  const api = show(menus());
  const header = await list('Links of the menu');
  click('Add a link', header);
  click('Save the links');
  expect(await within(header).findByText('Enter 1 to 40 characters.')).toBeInTheDocument();
  expect(within(header).getByText('Choose a page or type an address.')).toBeInTheDocument();
  type(/^Text/, 'Sale', header);
  type('Leads to', '/deals', header);
  click('Add a column');
  type(/^Title/, 'Help');
  const column = await list('Links of column 1');
  type(/^Text/, 'Blog', column);
  type('Leads to', 'somewhere', column);
  api.set(`PUT ${MENUS}`, { status: 422, body: { error: 'Look again.', fields: { 'footer.0.links.0.link': 'Use a page of the shop.' } } });
  click('Save the links');
  expect(await within(column).findByText('Use a page of the shop.')).toBeInTheDocument();
  expect(api.to(`PUT ${MENUS}`)[0]!.body).toEqual({ version: 0, header: [{ label: 'Sale', link: '/deals' }], footer: [{ title: 'Help', links: [{ label: 'Blog', link: 'somewhere' }] }] });
  type('Leads to', 'https://blog.example', column);
  api.set(`PUT ${MENUS}`, full);
  click('Save the links');
  expect(await screen.findByText('Shoppers see the new links.')).toBeInTheDocument();
  expect(await screen.findByText(/Last changed .* by asha@acme.com/)).toBeInTheDocument();
});

test('members only look, and a problem can be tried again', async () => {
  const api = show({ status: 500, body: { error: 'No answer.' } }, 'member');
  expect(await screen.findByText('No answer.')).toBeInTheDocument();
  api.set(`GET ${MENUS}`, full);
  fireEvent.click(screen.getByRole('button', { name: /again/i }));
  const header = await list('Links of the menu');
  await waitFor(() => expect(within(header).getByRole('textbox', { name: /Text/ })).toBeDisabled());
  expect(screen.queryByRole('button', { name: 'Save the links' })).not.toBeInTheDocument();
});
