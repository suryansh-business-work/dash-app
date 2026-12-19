import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { Entry, Health } from './api.ts';
import { ADMIN, definition, member, owner } from './fixtures.ts';
import { PersonHealth, signed } from './Health.tsx';

const PATH = `${ADMIN}/members/asha%40acme.com/health`;
const entry = (extra: Partial<Entry> = {}): Entry => ({
  id: 'e1', number: 'P-1', points: -20, reason: 'Late again', by: 'owner@acme.com', at: '2026-12-18T10:00:00Z', was: [], removed: null, appeal: null, ...extra,
});
const health = (items: Entry[], score = 80): Health => ({ email: 'asha@acme.com', base: 100, sum: score - 100, score, band: score > 70 ? 'good' : 'low', items });
const open = (who = owner) => renderPage(<PersonHealth email="asha@acme.com" />, { definition, session: who });
const dialog = () => within(screen.getByRole('dialog'));

describe('The health of an account', () => {
  it('takes points with a reason, and shows the score it makes', async () => {
    const api = mockApi({ [`GET ${PATH}`]: health([], 100), [`POST ${PATH}`]: { status: 201, body: health([entry()]) } });
    open();
    expect(await screen.findByText('Everyone starts with 100 points.')).toBeInTheDocument();
    expect(screen.getByText('No points were given or taken yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Give or take points' }));
    await userEvent.clear(dialog().getByLabelText('Points'));
    expect(dialog().getByText('The score becomes 100 of 100.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Save points' }));
    expect(await dialog().findByText('Enter a whole number from 1 to 100.')).toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText('Points'), '20');
    await userEvent.type(dialog().getByLabelText('Reason'), 'Late again');
    expect(dialog().getByText('The score becomes 80 of 100.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Save points' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${PATH}`)[0]!.body).toEqual({ points: -20, reason: 'Late again' });
    expect(api.to(`GET ${PATH}`)).toHaveLength(2);
  });

  it('corrects and takes back', async () => {
    const api = mockApi({ [`GET ${PATH}`]: health([entry(), entry({ id: 'e3', number: 'P-3', points: 5 })]), [`PUT ${PATH}/e1`]: health([]), [`POST ${PATH}/e1/remove`]: health([]) });
    open();
    expect(await screen.findByRole('img', { name: 'Account health: 80 out of 100' })).toBeInTheDocument();
    expect(screen.getByText('Started with 100, −20 since.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Correct P-3' }));
    expect(dialog().getByRole('radio', { name: 'Give points' })).toBeChecked();
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Correct P-1' }));
    await userEvent.click(dialog().getByRole('radio', { name: 'Give points' }));
    expect(dialog().getByText('The score becomes 100 of 100.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Save the correction' }));
    await waitFor(() => expect(api.to(`PUT ${PATH}/e1`)[0]?.body).toEqual({ points: 20, reason: 'Late again' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Take back P-1' }));
    await userEvent.type(dialog().getByLabelText('Reason'), 'Wrong person');
    await userEvent.click(dialog().getByRole('button', { name: 'Take back' }));
    await waitFor(() => expect(api.to(`POST ${PATH}/e1/remove`)[0]?.body).toEqual({ reason: 'Wrong person' }));
  });

  it('tells the person all of it, and how to appeal', async () => {
    const before = { points: -30, reason: 'Late', by: 'admin@acme.com', at: '2026-12-18T11:00:00Z' };
    const removed = { at: '2026-12-19T10:00:00Z', by: 'legal@acme.com', reason: 'Appeal APL-2 was accepted.' };
    mockApi({
      [`GET ${PATH}`]: health([
        entry({ was: [before], appeal: { number: 'APL-1', status: 'pending', note: '' } }),
        entry({ id: 'e2', number: 'P-2', removed, appeal: { number: 'APL-2', status: 'accepted', note: 'Fair enough' } }),
        entry({ id: 'e3', number: 'P-3', points: 5, appeal: { number: 'APL-3', status: 'odd', note: '' } }),
      ], 30),
    });
    open(member);
    expect(await screen.findByText(/Before: −30, Late$/)).toBeInTheDocument();
    expect(screen.getByText('Low')).toBeInTheDocument();
    expect(screen.getByText('Appeal waiting')).toBeInTheDocument();
    expect(screen.getByText('APL-2: Fair enough')).toBeInTheDocument();
    expect(screen.getByText(/Appeal APL-2 was accepted\.$/)).toBeInTheDocument();
    expect(screen.getByText(/Send an appeal to your organization/)).toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
    expect(signed(5)).toBe('+5');
  });

  it('says what went wrong', async () => {
    mockApi({ [`GET ${PATH}`]: { status: 500, body: { error: 'Points are down' } } });
    open();
    expect(await screen.findByText('Points are down')).toBeInTheDocument();
  });
});
