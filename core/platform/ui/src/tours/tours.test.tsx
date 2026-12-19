import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { PortalApp } from '../PortalApp.tsx';
import { definition as sample, session } from '../test/fixtures.ts';
import { mockApi, renderPage, sessionAs } from '../testing.tsx';
import type { PortalDefinition, Session } from '../types.ts';
import { Tours } from './Tours.tsx';
import { playTour, toursOf } from './tours.ts';

const definition: PortalDefinition = {
  ...sample,
  tours: [
    { id: 'deals', title: 'Deals', steps: [{ section: 'deals', target: 'page', title: 'The deals', text: 'All of them.' }, { section: 'gone', title: 'Gone', text: 'Not yours.' }, { title: 'That is it', text: 'Good luck.' }] },
    { id: 'hidden', title: 'Hidden', steps: [{ section: 'gone', title: 'Gone', text: 'Not yours.' }] },
  ],
};
const page = { items: [], total: 0, page: 1, pageSize: 25 };
const open = (who: Session, path = '/o/acme') => {
  window.history.pushState(null, '', path);
  const api = mockApi({ 'GET /api/session': who, 'GET /api/o/acme/summary': { kpis: [], charts: [] }, 'GET /api/o/acme/m/deals': page, 'PUT /api/tours/start': { status: 204 }, 'PUT /api/tours/deals': { status: 500, body: { error: 'down' } } });
  render(<PortalApp definition={definition} />);
  return api;
};
const step = (name: string) => screen.findByRole('dialog', { name });

/** Everything on the page has a place on the screen, except what `hidden` picks. */
function drawn(hidden: (element: Element) => boolean = () => false) {
  vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(function rects(this: Element) {
    return (hidden(this) ? [] : [new DOMRect(10, 10, 100, 30)]) as unknown as DOMRectList;
  });
  Element.prototype.scrollIntoView = vi.fn();
}

beforeEach(() => drawn());

it('leaves out the steps of pages somebody cannot open, and a tour without any step', () => {
  const tours = toursOf(definition, sample.sections);
  expect(tours.map((tour) => [tour.id, tour.steps.length])).toEqual([['start', 4], ['deals', 2]]);
  expect(toursOf(sample, []).map((tour) => tour.id)).toEqual(['start']);
});

describe('the tours of a portal', () => {
  it('offers the short one once, shows each part, and remembers it for the person', async () => {
    const api = open({ ...session, tours: [] });
    const offer = await screen.findByRole('complementary', { name: 'Guided tour' });
    // It has a place of its own and never lies on the page's buttons.
    expect(offer).not.toHaveStyle({ position: 'fixed' });
    await userEvent.click(within(offer).getByRole('button', { name: 'Show me' }));
    const first = await step('The menu');
    expect(first).toHaveAccessibleDescription(/Every page of CRM is here/);
    expect(first).toHaveFocus();
    expect(first).toHaveTextContent('Getting around: 1 of 4');
    const menu = document.querySelector<HTMLElement>('[data-tour="menu"]')!;
    await waitFor(() => expect(menu.style.outline).toContain('3px'));

    fireEvent.keyDown(first, { key: 'ArrowRight' });
    const second = await step('Your organization');
    expect(menu.style.outline).toBe('');
    expect(second).toHaveFocus();
    fireEvent.keyDown(second, { key: 'ArrowLeft' });
    fireEvent.keyDown(await step('The menu'), { key: 'ArrowLeft' });
    for (const next of ['Your organization', 'The other apps', 'Your account']) {
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Next' }));
      await step(next);
    }
    await userEvent.click(screen.getByRole('button', { name: 'Back' }));
    await step('The other apps');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await userEvent.click(screen.getByRole('button', { name: 'Done' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to('PUT /api/tours/start')).toHaveLength(1);
    expect(screen.queryByRole('complementary', { name: 'Guided tour' })).not.toBeInTheDocument();
  });

  it('plays a tour again from the account menu, and opens the page of a step', async () => {
    const api = open({ ...session, tours: ['start', 'deals'] });
    await userEvent.click(await screen.findByRole('button', { name: /Account: Asha Rao/ }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Tour: Deals' }));
    const card = await step('The deals');
    expect(window.location.pathname).toBe('/o/acme/deals');
    fireEvent.keyDown(card, { key: 'Enter' });
    await userEvent.click(within(card).getByRole('button', { name: 'Next' }));
    const end = await step('That is it');
    fireEvent.keyDown(end, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.calls.some((call) => call.method === 'PUT')).toBe(false);
  });

  it('offers a page its own tour when the page opens, and takes no for an answer', async () => {
    const api = open({ ...session, tours: ['start'] }, '/o/acme/deals');
    const offer = await screen.findByRole('complementary', { name: 'Guided tour' });
    expect(offer).toHaveTextContent('New here? Take the tour “Deals”.');
    await userEvent.click(within(offer).getByRole('button', { name: 'Not now' }));
    expect(screen.queryByRole('complementary', { name: 'Guided tour' })).not.toBeInTheDocument();
    await waitFor(() => expect(api.to('PUT /api/tours/deals')).toHaveLength(1));
  });

  it('stands in the middle when the part is not on the screen, and stops looking for it', async () => {
    vi.useFakeTimers();
    drawn(() => true);
    mockApi({});
    renderPage(<Tours tours={toursOf(definition, [])} section="overview" />, { session: sessionAs('crm') });
    expect(screen.queryByRole('complementary')).not.toBeInTheDocument();
    act(() => playTour('start'));
    act(() => vi.advanceTimersByTime(5000));
    expect(screen.getByRole('dialog', { name: 'The menu' })).toHaveFocus();
    expect(vi.getTimerCount()).toBeLessThan(5);
    fireEvent.click(document.querySelector('.MuiBackdrop-root')!);
    expect(screen.getByRole('dialog', { name: 'The menu' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'End tour' }));
    vi.useRealTimers();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
