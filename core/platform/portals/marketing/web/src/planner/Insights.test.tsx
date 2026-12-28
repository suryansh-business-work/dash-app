import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, owner } from '../fixtures.ts';
import { Insights, type PostInsights } from './Insights.tsx';

const path = `${API}/planner/posts/p1/insights`;
const show = (answer: unknown, about?: string) => {
  const api = mockApi({ [`GET ${path}`]: answer });
  renderPage(<Insights path={path} about={about} />, { definition, session: owner });
  return api;
};
const press = (name: string) => userEvent.click(screen.getByRole('button', { name }));

describe('Insights of a post', () => {
  it('shows figures, likes by country, ages, sources and days', async () => {
    const told: PostInsights = {
      network: 'youtube', figures: [{ key: 'views', value: 1200 }, { key: 'averageSeconds', value: 21.46 }, { key: 'newOne', value: 1 }],
      countries: [{ name: 'IN', views: 90, likes: 12 }, { name: 'US', views: 10, likes: null }, { name: 'Somewhere', views: 1 }, { name: null, views: 1 }],
      cities: [], ages: [{ name: '25-34', gender: 'male', percent: 41.5 }, { name: '35-44', percent: 2 }], sources: [{ name: 'YT_SEARCH', views: 4 }], devices: [{ name: 'MOBILE', views: 80 }],
      days: [{ name: '2026-12-28', views: 5, likes: 1 }], notes: ['Two days behind.'],
    };
    const api = show(told);
    expect(screen.queryByRole('table')).toBeNull();
    await press('Detailed insights');
    const all = within(await screen.findByRole('table', { name: 'Insights' }));
    for (const text of ['1,200', '21.5', 'newOne']) expect(all.getByText(text)).toBeInTheDocument();
    const places = within(screen.getByRole('table', { name: 'Countries' }));
    expect(places.getByRole('row', { name: 'India 90 12' })).toBeInTheDocument();
    expect(places.getByRole('row', { name: 'United States 10 —' })).toBeInTheDocument();
    for (const text of ['Somewhere', 'Unknown']) expect(places.getByText(text)).toBeInTheDocument();
    for (const text of ['25-34, male', '35-44', 'Yt search', 'Mobile', 'Two days behind.']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.queryByRole('table', { name: 'Cities' })).toBeNull();
    expect(screen.getByRole('table', { name: 'The last 28 days' })).toBeInTheDocument();
    await press('Read again');
    expect(api.to(`GET ${path}`)).toHaveLength(2);
  });

  it('keeps the people of the whole account apart, and says why nothing came', async () => {
    const api = show({ status: 400, body: { error: 'Press Authorize again' } }, 'Winter menu');
    await press('Detailed insights of Winter menu');
    expect(await screen.findByText('Press Authorize again')).toBeInTheDocument();
    api.set(`GET ${path}`, { network: 'instagram', figures: [], audience: { countries: [{ name: 'IN', people: 140 }] }, notes: [] });
    await press('Detailed insights of Winter menu');
    expect(await screen.findByRole('table', { name: 'Countries, whole account' })).toBeInTheDocument();
    expect(screen.queryByRole('table', { name: 'Insights' })).toBeNull();
  });
});
