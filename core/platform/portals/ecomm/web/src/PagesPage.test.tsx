import { mockApi, record } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import { PagesPage } from './PagesPage.tsx';
import { click, dialog, M, open, page, SHOP, type } from './test/fixtures.tsx';

test('the AI writes a page that shoppers do not see yet', async () => {
  const WRITE = `POST ${SHOP}/pages/write`;
  const api = mockApi({ [`GET ${M('pages')}`]: page([]), [WRITE]: { status: 502, body: { error: 'The AI did not answer with a usable page.' } } });
  open(<PagesPage title="Shop pages" />, '/o/acme/pages');
  expect(await screen.findByRole('heading', { name: 'Shop pages', level: 1 })).toBeInTheDocument();
  click('Write a page with AI');
  const box = await dialog();
  click('Write', box);
  expect(await within(box).findByText('Fill this in.')).toBeInTheDocument();
  type(/^Title/, 'Delivery', box);
  type('What should be on it?', 'Weekdays only', box);
  click('Write', box);
  expect(await within(box).findByText('The AI did not answer with a usable page.')).toBeInTheDocument();
  const delivery = record({ title: 'Delivery', active: false }, { id: 'p1' });
  api.set(WRITE, delivery);
  api.set(`GET ${M('pages')}`, page([delivery]));
  click('Write', box);
  expect(await screen.findByText('"Delivery" is written and turned off. Open it to read it.')).toBeInTheDocument();
  expect((await screen.findAllByText('Delivery')).length).toBeGreaterThan(0);
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(api.to(WRITE).at(-1)!.body).toEqual({ title: 'Delivery', notes: 'Weekdays only' });
});
