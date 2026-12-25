import { checkForm, mockApi } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor } from '@testing-library/react';
import { linkOf, privateSchema, ReviewPage } from '../ReviewPage.tsx';
import { click, refused, type } from './fixtures.tsx';

const at = { org: 'acme', code: 'ABCDEFGH23' };
const R = '/api/public/customers/acme/reviews/ABCDEFGH23';
const page = { business: 'Acme', place: 'Acme', city: 'Lucknow', google: 'https://g.page/r/x/review' };

function visit(routes: Record<string, unknown>) {
  const api = mockApi(routes);
  const counted = () => api.to(`POST ${R}/count`).map((c) => (c.body as { what: string }).what);
  return { api, counted, ...render(<ReviewPage at={at} />) };
}
const google = () => screen.findByRole('link', { name: 'Write a review on Google' });

describe('the page of a review link', () => {
  beforeEach(() => sessionStorage.clear());

  it('opens from the address of a link only', () => {
    expect(linkOf('/r/acme/ABCDEFGH23')).toEqual(at);
    expect(linkOf('/o/acme/reviews')).toBeNull();
  });

  it('shows every guest the same way to Google, before and after they choose any stars', async () => {
    const { counted } = visit({ [`GET ${R}`]: page, [`POST ${R}/count`]: { counted: true } });
    expect(await google()).toHaveAttribute('href', page.google);
    expect(screen.getByText('Lucknow')).toBeInTheDocument();
    for (const stars of ['5 of 5', '1 of 5']) {
      await click(stars, 'radio');
      expect(await screen.findByText('Thank you.')).toBeInTheDocument();
      expect(await google()).toHaveAttribute('href', page.google);
    }
    // Few stars open the private form as well; the way to Google stays above it.
    expect(screen.getByRole('form', { name: 'Tell us privately' })).toBeInTheDocument();
    await click('Write a review on Google', 'link');
    await waitFor(() => expect(counted()).toEqual(['scans', 'stars', 'google']));
  });

  it('takes a private message from whoever wants', async () => {
    expect(checkForm(privateSchema, { text: '' }).errors).toEqual({ text: 'Tell us what happened.' });
    sessionStorage.setItem('review-link-ABCDEFGH23', '1');
    const { api, counted } = visit({ [`GET ${R}`]: { ...page, business: 'Acme Foods', google: '' }, [`POST ${R}/private`]: { status: 422, body: { error: 'Check the fields.', fields: { contact: 'Enter your phone number or email.' } } } });
    expect(await screen.findByText('Acme Foods, Lucknow')).toBeInTheDocument();
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
    // Counting fails here (nothing answers it), and the guest does not notice.
    await click('4 of 5', 'radio');
    expect(screen.queryByRole('form')).not.toBeInTheDocument();
    await click('Tell us privately');
    type(/^What happened/, 'Cold tea');
    type(/^Phone or email/, 'x');
    await click('Send');
    expect(await screen.findByText('Enter your phone number or email.')).toBeInTheDocument();
    type(/^Phone or email/, 'mei@example.com');
    api.set(`POST ${R}/private`, { thanks: true });
    await click('Send');
    expect(await screen.findByText('Thank you. The team has your message.')).toBeInTheDocument();
    expect(api.to(`POST ${R}/private`)[1]!.body).toEqual({ text: 'Cold tea', name: '', contact: 'mei@example.com', stars: 4 });
    expect(counted()).toEqual(['stars']);
  });

  it('says when a link is over or the server is away', async () => {
    const { unmount } = visit({});
    expect(await screen.findByText('This link is no longer in use.')).toBeInTheDocument();
    unmount();
    visit({ [`GET ${R}`]: refused('Away', 500) });
    expect(await screen.findByText(/could not be opened/)).toBeInTheDocument();
  });
});
