import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { admin, allowance, API, member } from './fixtures.ts';
import { Requests } from './Requests.tsx';

const LIST = `${API}/m/limit-requests`;
const pending = record({ requestedBy: 'asha@acme.com', scope: 'person', target: 'asha@acme.com', requestedUsd: 5, reason: 'Customer backlog this week', limitUsd: 5, usedUsd: 5, status: 'pending' }, { id: 'q1' });
const answered = record({ requestedBy: 'ravi@acme.com', scope: 'person', target: 'ravi@acme.com', requestedUsd: 2, reason: 'A report', status: 'approved', grantedUsd: 2, grantMode: 'always' }, { id: 'q2' });
const page = (items = [pending, answered]) => ({ items, total: items.length, page: 1, pageSize: 100 });

describe('Requests for more AI usage', () => {
  it('shows admins the waiting requests and, on demand, every one', async () => {
    mockApi({ [`GET ${LIST}`]: page() });
    renderPage(<Requests title="Requests" />, { session: admin });
    const table = await screen.findByRole('table', { name: 'Requests' });
    expect(within(table).getByText('Customer backlog this week')).toBeInTheDocument();
    expect(within(table).queryByText('ravi@acme.com')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All' }));
    expect(screen.getByText('$2.00 every period')).toBeInTheDocument();
  });

  it('needs a reason to decline', async () => {
    const api = mockApi({ [`GET ${LIST}`]: page(), [`POST ${API}/limit-requests/q1/decide`]: { request: pending, allowance: allowance(), stillStopped: false } });
    renderPage(<Requests title="Requests" />, { session: admin });
    await userEvent.click(await screen.findByRole('button', { name: 'Answer' }));
    const dialog = screen.getByRole('dialog', { name: 'Request from asha@acme.com' });
    await userEvent.click(within(dialog).getByLabelText('Decline'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Decline' }));
    expect(await within(dialog).findByText('Say why you decline.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/limit-requests/q1/decide`)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText('Why you decline'), 'Budget is spent');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Decline' }));
    expect(api.to(`POST ${API}/limit-requests/q1/decide`)[0]?.body).toEqual({ approve: false, mode: 'this-period', note: 'Budget is spent' });
  });

  it('raises the limit for good and warns when another limit still stops them', async () => {
    const api = mockApi({ [`GET ${LIST}`]: page(), [`POST ${API}/limit-requests/q1/decide`]: { request: pending, allowance: allowance(), stillStopped: true } });
    renderPage(<Requests title="Requests" />, { session: admin });
    await userEvent.click(await screen.findByRole('button', { name: 'Answer' }));
    const dialog = screen.getByRole('dialog');
    const amount = within(dialog).getByLabelText('USD to give');
    await userEvent.clear(amount);
    await userEvent.type(amount, '0');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Give' }));
    expect(await within(dialog).findByText('Enter 0.01 or more.')).toBeInTheDocument();
    await userEvent.clear(amount);
    await userEvent.type(amount, '10');
    await userEvent.click(within(dialog).getByLabelText('Raise the limit for every period'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Give' }));
    expect(api.to(`POST ${API}/limit-requests/q1/decide`)[0]?.body).toEqual({ approve: true, amountUsd: 10, mode: 'always', note: '' });
    expect(await screen.findByText(/still stopped by another limit/)).toBeInTheDocument();
  });

  it('shows a member their own requests and holds a second one', async () => {
    mockApi({ [`GET ${LIST}`]: page([pending]) });
    renderPage(<Requests title="Requests" />, { session: member });
    expect(await screen.findByText('You already have a request waiting for an answer.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Ask for more' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Answer' })).not.toBeInTheDocument();
  });

  it('says when nothing waits, and when there are no requests at all', async () => {
    mockApi({ [`GET ${LIST}`]: page([]) });
    renderPage(<Requests title="Requests" />, { session: admin });
    expect(await screen.findByText('No requests are waiting.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All' }));
    expect(screen.getByText('No requests yet.')).toBeInTheDocument();
  });

  it('shows unknown and missing statuses, a note and a one-period grant', async () => {
    mockApi({ [`GET ${LIST}`]: page([
      record({ requestedBy: 'a@acme.com', requestedUsd: 1, reason: 'One', status: 'approved', grantedUsd: 1, grantMode: 'this-period', decisionNote: 'Enjoy' }, { id: 'q3' }),
      record({ requestedBy: 'b@acme.com', requestedUsd: 1, reason: 'Two', status: 'withdrawn' }, { id: 'q4' }),
      record({ requestedBy: 'c@acme.com', requestedUsd: 1, reason: 'Three' }, { id: 'q5' }),
    ]) });
    renderPage(<Requests title="Requests" />, { session: admin });
    await userEvent.click(screen.getByRole('button', { name: 'All' }));
    const rows = within(await screen.findByRole('table', { name: 'Requests' })).getAllByRole('row');
    expect(rows[1]).toHaveTextContent('$1.00 this period Enjoy');
    expect(rows[2]).toHaveTextContent('withdrawn');
    expect(within(rows[3]!).getAllByRole('cell')[4]).toHaveTextContent('—');
  });

  it('shows the request for a channel with no limit, closes the warning and the dialog', async () => {
    const channel = record({ requestedBy: 'asha@acme.com', scope: 'channel', target: 'web', reason: 'Traffic spike today', limitUsd: null, usedUsd: 3, status: 'pending' }, { id: 'q1' });
    const api = mockApi({ [`GET ${LIST}`]: page([channel]), [`POST ${API}/limit-requests/q1/decide`]: { request: channel, allowance: allowance(), stillStopped: true } });
    renderPage(<Requests title="Requests" />, { session: admin });
    await userEvent.click(await screen.findByRole('button', { name: 'Answer' }));
    let dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('No limit')).toBeInTheDocument();
    expect(within(dialog).getByText('channel web')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('USD to give')).toHaveValue('');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/limit-requests/q1/decide`)).toHaveLength(0);

    await userEvent.click(screen.getByRole('button', { name: 'Answer' }));
    dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('USD to give'), '4');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Give' }));
    const warning = await screen.findByText(/still stopped by another limit/);
    await userEvent.click(within(warning.closest('[role="alert"]') as HTMLElement).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText(/still stopped by another limit/)).not.toBeInTheDocument();
  });

  it('clears the warning when the answer leaves them free to go on', async () => {
    mockApi({ [`GET ${LIST}`]: page(), [`POST ${API}/limit-requests/q1/decide`]: { request: pending, allowance: allowance(), stillStopped: false } });
    renderPage(<Requests title="Requests" />, { session: admin });
    await userEvent.click(await screen.findByRole('button', { name: 'Answer' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Give' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.queryByText(/still stopped by another limit/)).not.toBeInTheDocument();
  });

  it('lets a member ask for more, or change their mind', async () => {
    const api = mockApi({ [`GET ${LIST}`]: page([]), [`POST ${API}/limit-requests`]: pending });
    renderPage(<Requests title="Requests" />, { session: member });
    expect(await screen.findByText('You have not asked for more yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask for more' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Ask for more' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Extra USD/), '3');
    await userEvent.type(within(dialog).getByLabelText(/What it is for/), 'Month-end reports');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send request' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/limit-requests`)[0]?.body).toEqual({ amountUsd: 3, reason: 'Month-end reports' });
    expect(api.to(`GET ${LIST}`).length).toBeGreaterThan(1);
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${LIST}`]: { status: 500, body: { error: 'Something went wrong on our side. Try again.' } } });
    renderPage(<Requests title="Requests" />, { session: admin });
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});
