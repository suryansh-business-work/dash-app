import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ComponentType } from 'react';
import { describe, expect, it } from 'vitest';
import { ADMIN, definition, M, member, owner } from './fixtures.ts';
import { Departments, Locations, Partners, Policies, Subscribers } from './Lists.tsx';

const pageOf = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 25 });
const show = (Page: ComponentType<{ title: string }>, session = owner) => renderPage(<Page title="The list" />, { definition, session });

describe('The plain lists', () => {
  it.each([
    ['departments', Departments],
    ['locations', Locations],
    ['policies', Policies],
    ['partners', Partners],
  ])('%s: owners write, plain members read', async (module, Page) => {
    mockApi({ [`GET ${M}/${module}`]: pageOf([]) });
    const { unmount } = show(Page);
    expect(await screen.findByRole('heading', { level: 1, name: 'The list' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^New / })).toBeInTheDocument();
    expect(screen.queryByText(/You can look but not edit/)).not.toBeInTheDocument();
    unmount();
    show(Page, member);
    expect(await screen.findByText(/You can look but not edit/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^New / })).not.toBeInTheDocument();
  });

  it('leaves the zones of a location to the Service areas page', async () => {
    mockApi({ [`GET ${M}/locations`]: pageOf([]) });
    show(Locations);
    await userEvent.click(await screen.findByRole('button', { name: /^New / }));
    const dialog = within(await screen.findByRole('dialog'));
    expect(dialog.getByLabelText(/^Launch note/)).toBeInTheDocument();
    expect(dialog.queryByLabelText(/^Zones/)).not.toBeInTheDocument();
  });
});

describe('Partners', () => {
  it('keeps the people of a partner on their own tab', async () => {
    mockApi({ [`GET ${M}/partners`]: pageOf([]), [`GET ${ADMIN}/members`]: { items: [] } });
    show(Partners);
    await userEvent.click(await screen.findByRole('button', { name: /^New / }));
    const dialog = within(await screen.findByRole('dialog'));
    expect(dialog.queryByLabelText(/^People/)).not.toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('tab', { name: 'People' }));
    expect(await screen.findByText('No partners yet. Add a company first.')).toBeInTheDocument();
  });
});

describe('Subscribers', () => {
  const INTEREST = `GET ${ADMIN}/plan-interest`;
  const asha = record({ email: 'asha@home.in', status: 'subscribed' });
  const none = { plan: null, subscribed: 0, members: 0, unsubscribed: 0, id: '', told: 0, notReached: 0, toTell: 0 };

  it('shows owners how many wait for each plan', async () => {
    const api = mockApi({
      [`GET ${M}/membership-subscribers`]: pageOf([asha]),
      [INTEREST]: { total: { plan: null, subscribed: 14, members: 3, unsubscribed: 1 }, plans: [{ ...none, id: 'p1', plan: 'Gold', subscribed: 12, members: 3, unsubscribed: 1, told: 5, toTell: 7 }, { ...none, plan: 'Free', id: 'p2' }, { ...none, subscribed: 2 }] },
    });
    const { unmount } = show(Subscribers);
    const table = within(await screen.findByRole('table', { name: 'Interest by plan' }));
    expect(table.getByText('Gold')).toBeInTheDocument();
    expect(table.getByText('No plan named')).toBeInTheDocument();
    expect(table.queryByText('Free')).not.toBeInTheDocument();
    expect(screen.getByText('14')).toBeInTheDocument();
    unmount();
    api.set(INTEREST, { total: none, plans: [none] });
    show(Subscribers);
    expect(await screen.findByText('Waiting to hear')).toBeInTheDocument();
    expect(screen.queryByText('Interest by plan')).not.toBeInTheDocument();
  });

  it('tells those who wait for a plan that it is open', async () => {
    const tell = `POST ${ADMIN}/plan-interest/tell`;
    const api = mockApi({
      [`GET ${M}/membership-subscribers`]: pageOf([asha]), [tell]: { sent: 5, left: 2 },
      [INTEREST]: { total: { ...none, subscribed: 7 }, plans: [{ ...none, id: 'p1', plan: 'Gold', subscribed: 7, toTell: 7 }, { ...none, id: 'p2', plan: 'Silver', subscribed: 1, told: 1 }, { ...none, subscribed: 2 }] },
    });
    show(Subscribers);
    expect(await screen.findByRole('button', { name: 'Tell them: Silver' })).toBeDisabled();
    expect(within(screen.getByRole('table', { name: 'Interest by plan' })).getAllByText('—').length).toBeGreaterThan(0);
    await userEvent.click(screen.getByRole('button', { name: 'Tell them: Gold' }));
    const d = within(await screen.findByRole('dialog'));
    expect(d.getByText(/7 people get one email each/)).toBeInTheDocument();
    await userEvent.clear(d.getByLabelText(/Subject/));
    await userEvent.click(d.getByRole('button', { name: 'Send the emails' }));
    expect(await d.findByText('Use from 1 to 150 characters.')).toBeInTheDocument();
    await userEvent.click(d.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Tell them: Gold' }));
    await userEvent.clear(within(await screen.findByRole('dialog')).getByLabelText(/Subject/));
    await userEvent.type(within(screen.getByRole('dialog')).getByLabelText(/Subject/), 'Gold!');
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Send the emails' }));
    expect(await screen.findByText('5 emails are on their way. 2 people still wait: send again for the rest.')).toBeInTheDocument();
    expect(api.to(tell)[0]!.body).toMatchObject({ plan: 'p1', subject: 'Gold!' });
    api.set(tell, { sent: 2, left: 0 });
    await userEvent.click(await screen.findByRole('button', { name: 'Tell them: Gold' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Send the emails' }));
    expect(await screen.findByText('2 emails are on their way.')).toBeInTheDocument();
  });

  it('shows a failed count, and no counts to a plain member', async () => {
    const api = mockApi({ [`GET ${M}/membership-subscribers`]: pageOf([]), [INTEREST]: { status: 500, body: { error: 'Counting failed' } } });
    const { unmount } = show(Subscribers);
    expect(await screen.findByText('Counting failed')).toBeInTheDocument();
    unmount();
    const before = api.to(INTEREST).length;
    show(Subscribers, member);
    expect(await screen.findByText(/You can look but not edit/)).toBeInTheDocument();
    expect(api.to(INTEREST)).toHaveLength(before);
  });
});
