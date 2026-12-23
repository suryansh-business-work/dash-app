import { formatDateTime, formatMoney } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { API, definition, member } from './fixtures.ts';
import { Journeys } from './Journeys.tsx';

const at = '2026-12-18T10:00:00Z';
const click = { id: 'c1', at, platform: 'Instagram', device: 'mobile', browser: 'Safari', country: 'IN', city: 'Pune', private: false, steps: [] };

it('shows how far people got and what each did', async () => {
  const path = `GET ${API}/links/l1/journeys`;
  const api = mockApi({ [path]: { status: 500, body: { error: 'Down' } } });
  renderPage(<Journeys link="l1" days={7} />, { definition, session: member });
  expect(await screen.findByText('Down')).toBeInTheDocument();
  api.set(path, {
    clicks: 3, value: 1200, funnel: [{ kind: 'visit', clicks: 1, share: 33.3 }, { kind: 'order', clicks: 1, share: 33.3 }],
    rows: [
      { ...click, steps: [{ kind: 'visit', page: '/sale', value: null, at }, { kind: 'order', page: '/done', value: 1200, at }] },
      { ...click, id: 'c2' }, { ...click, id: 'c3', private: true },
    ],
  });
  await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
  expect(await screen.findByText(`Ordered · ${formatMoney(1200)} · /done · ${formatDateTime(at)}`)).toBeInTheDocument();
  expect(screen.getByText(`Opened the website · /sale · ${formatDateTime(at)}`)).toBeInTheDocument();
  expect(screen.getByText('Nothing known')).toBeInTheDocument();
  expect(screen.getByText('Asked not to be followed')).toBeInTheDocument();
  expect(screen.getByText(/Orders so far/)).toBeInTheDocument();
  await userEvent.type(screen.getByLabelText('Search'), 'Ordered');
  expect(api.to(path).at(-1)!.query.get('days')).toBe('7');
});

it('shows no money without orders', async () => {
  mockApi({ [`GET ${API}/links/l1/journeys`]: { clicks: 0, value: 0, funnel: [], rows: [] } });
  renderPage(<Journeys link="l1" days={0} />, { definition, session: member });
  expect(await screen.findByText(/Counted on websites/)).toBeInTheDocument();
  expect(screen.queryByText(/Orders so far/)).not.toBeInTheDocument();
});
