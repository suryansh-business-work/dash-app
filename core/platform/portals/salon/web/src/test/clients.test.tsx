import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { custom } from '../custom.tsx';
import { sellSchema } from '../Plans.tsx';
import { answer, API, click, find, here, list, M, open, page, pick, rec, refused } from './fixtures.tsx';

describe('clients', () => {
  const answerOf = (client: Record<string, unknown>) => ({
    client: rec('c1', { name: 'Ida Moe', phone: '+91 98765 43210', ...client }),
    appointments: [page({ status: 'done' }).appointment],
    packages: [rec('x1', { sessions: 5, left: 3, until: '2027-01-01', status: 'active' }, { package: '5 cuts' })],
    memberships: [rec('x2', { discountPercent: 10, until: '2027-06-01', status: 'ended' }, { membership: 'Club' }), rec('x3', { label: 'Ida · Old club', discountPercent: 5, until: '2026-01-01', status: 'ended' })],
  });

  it('are found with their history', async () => {
    open(custom.clients!, 'clients', { [`GET ${API}/clients/c1`]: answerOf({ allergies: 'Ammonia', visits: 2, spent: 900 }), [`GET ${M}/clients/c1`]: rec('c1', { name: 'Ida Moe' }) });
    await find(/^Client/, /Ida Moe/);
    await waitFor(() => expect(here()).toBe('/clients?client=c1'));
    expect(await screen.findByText('Careful: Ammonia')).toBeInTheDocument();
    expect(screen.getByText('3 of 5')).toBeInTheDocument();
    expect(screen.getByText('Ida · Old club')).toBeInTheDocument();
    expect(screen.getByText('Spent')).toBeInTheDocument();
    fireEvent.click(screen.getByText('Haircut, Facial'));
    expect(here()).toBe('/appointments/a1');
  });

  it('show no money to members, and can be let go of', async () => {
    open(custom.clients!, 'clients?client=c1', { [`GET ${API}/clients/c1`]: answerOf({ spent: null }), [`GET ${M}/clients/c1`]: rec('c1', { name: 'Ida Moe' }) }, 'member');
    expect(await screen.findByText('Likes')).toBeInTheDocument();
    expect(screen.queryByText('Spent')).not.toBeInTheDocument();
    fireEvent.click(await screen.findByLabelText('Clear'));
    await waitFor(() => expect(here()).toBe('/clients'));
  });
});

describe('packages and memberships', () => {
  const sold = { [`GET ${M}/client-packages`]: list(rec('x1', { label: 'Ida · 5 cuts', sessions: 5, left: 3, until: '2027-01-01', status: 'active' }, { client: 'Ida Moe', package: '5 cuts' })), [`GET ${M}/client-memberships`]: list(rec('x2', { discountPercent: 10, until: '2027-06-01', status: 'ended' }, { client: 'Ida Moe', membership: 'Club' })) };

  it('are sold', async () => {
    expect(checkForm(sellSchema, { kind: 'packages', client: '', plan: '', method: 'cash' }).errors).toEqual({ client: 'Find the client.', plan: 'Choose what they buy.' });
    let fail = true;
    const { api } = open(custom.plans!, 'plans', { ...sold, [`POST ${API}/memberships`]: () => { const now = fail; fail = false; return now ? refused('This is no longer sold.') : rec('x3', {}); } });
    await click('Membership', 'radio');
    await find(/^Client/, /Ida Moe/);
    await pick(/^Which one/, 'Club');
    await click('Sell');
    expect(await screen.findByText('This is no longer sold.')).toBeInTheDocument();
    await click('Sell');
    expect(await screen.findByText('Sold.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/memberships`)[1]!.body).toEqual({ client: 'c1', plan: 'm1', method: 'cash' });
    expect(here()).toBe('/plans?sold=1');
  });

  it('are cancelled by owners after asking', async () => {
    const { api } = open(custom.plans!, 'plans', { ...sold, [`POST ${API}/packages/x1/cancel`]: rec('x1', {}) });
    expect(await screen.findByText('10 % off')).toBeInTheDocument();
    await click('Cancel');
    await answer('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await click('Cancel');
    await answer('Yes');
    expect(await screen.findByText('Cancelled.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/packages/x1/cancel`)).toHaveLength(1);
  });

  it('are only shown to members', async () => {
    open(custom.plans!, 'plans', sold, 'member');
    expect(await screen.findByText('3 of 5 left')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
  });
});
