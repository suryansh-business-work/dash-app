import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { Offers, offerSchema, priceSchema } from '../Offers.tsx';
import { API, dialog, list, M, open, pick, press, record, type } from './fixtures.tsx';

const offer = (id: string, status: string, more: Record<string, unknown> = {}) => record(id, { title: `Deal ${id}`, kind: 'contract', party: 'Dairy Co', amount: 1200, status, ...more });

describe('offers', () => {
  it('check the form', () => {
    expect(checkForm(offerSchema, { title: '', kind: '', party: '', partyEmail: 'x', amount: '', validUntil: 'soon', terms: '' }).errors).toEqual({
      title: 'Say what the offer is for.', kind: 'Choose what kind of offer it is.', party: 'Name who the offer is for.', partyEmail: 'Use an email address.',
      amount: 'Enter the amount.', validUntil: 'Use a date like 2026-12-31.',
    });
    expect(checkForm(priceSchema, { amount: '0' }).errors).toEqual({ amount: 'Enter an amount above 0' });
  });

  it('are made, countered, revised, accepted and declined, and an accepted one has its agreement', async () => {
    const offers = list(offer('o1', 'draft'), offer('o2', 'countered', { counterAmount: 1100 }), offer('o3', 'accepted', { agreedAmount: 1100 }), offer('o4', 'declined'));
    const { api } = open(Offers, 'offers', { [`GET ${M}/offers`]: offers, [`POST ${API}/offers`]: { id: 'o9' }, [`POST ${API}/offers/o1/counter`]: {}, [`POST ${API}/offers/o2/revise`]: {}, [`POST ${API}/offers/o2/accept`]: {}, [`POST ${API}/offers/o1/decline`]: {} });
    await press('New offer');
    type(/^What it is for/, 'Milk');
    await pick(/^Kind/, 'Contract');
    type(/^Offered to/, 'Dairy Co');
    type(/^Our price/, '1200');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Save the offer' }));
    await waitFor(() => expect(api.to(`POST ${API}/offers`)).toHaveLength(1));
    expect(api.to(`POST ${API}/offers`)[0]!.body).toMatchObject({ title: 'Milk', kind: 'contract', party: 'Dairy Co', amount: 1200 });
    fireEvent.click((await screen.findAllByRole('button', { name: 'Their counter' }))[0]!);
    type(/^Their price/, '1100');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${API}/offers/o1/counter`)).toHaveLength(1));
    fireEvent.click(await screen.findByRole('button', { name: 'Our new price' }));
    fireEvent.change((await dialog()).getByRole('textbox', { name: /Our new price/ }), { target: { value: '1150' } });
    fireEvent.click((await dialog()).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${API}/offers/o2/revise`)).toHaveLength(1));
    fireEvent.click(screen.getAllByRole('button', { name: 'Accept' })[1]!);
    await waitFor(() => expect(api.to(`POST ${API}/offers/o2/accept`)).toHaveLength(1));
    fireEvent.click(screen.getAllByRole('button', { name: 'Decline' })[0]!);
    await waitFor(() => expect(api.to(`POST ${API}/offers/o1/decline`)).toHaveLength(1));
    expect(screen.getByRole('link', { name: 'Agreement PDF' }).getAttribute('href')).toBe(`${API}/offers/o3/agreement.pdf`);
    expect(screen.getByText(/agreed/)).toBeInTheDocument();
  });

  it('are sent by email with a link that is answered once', async () => {
    const { api } = open(Offers, 'offers', { [`GET ${M}/offers`]: list(offer('o1', 'draft', { partyEmail: 'buy@dairy.example' }), offer('o2', 'draft')), [`POST ${API}/offers/o1/send`]: { url: 'https://pos.example/s/abc', expiresAt: '' } });
    fireEvent.click(await screen.findByRole('button', { name: 'Send by email' }));
    expect(await screen.findByText(/https:\/\/pos.example\/s\/abc/)).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Send by email' })).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByText(/pos.example/)).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/offers/o1/send`)).toHaveLength(1);
  });

  it('say when there is none', async () => {
    open(Offers, 'offers', { [`GET ${M}/offers`]: list() });
    expect(await screen.findByText('No offer yet.')).toBeInTheDocument();
  });
});
