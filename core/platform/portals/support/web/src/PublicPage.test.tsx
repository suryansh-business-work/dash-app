import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it } from 'vitest';
import { PublicPage, publicPage } from './PublicPage.tsx';

afterEach(() => window.history.replaceState(null, '', '/'));

describe('The public pages', () => {
  it('reads the page from the address', () => {
    expect(publicPage('/s/abc_D-1')).toEqual({ kind: 'link', token: 'abc_D-1' });
    expect(publicPage('/help/acme-corp/')).toEqual({ kind: 'help', org: 'acme-corp' });
    expect(publicPage('/o/acme/s/tickets')).toBeNull();
    expect(publicPage('/help/')).toBeNull();
  });
});

describe('Rating a ticket', () => {
  const LINK = '/api/t/abc';
  const answer = (over: object = {}) => ({ kind: 'rating', org: { name: 'Acme Corp', logo: null }, page: { ticketNo: 'ST-ABC123', subject: 'Refund not received', rated: false, open: false, ...over } });
  const show = () => render(<PublicPage page={{ kind: 'link', token: 'abc' }} />);

  it('takes the stars and a comment once', async () => {
    const api = mockApi({ [`GET ${LINK}`]: answer(), [`POST ${LINK}`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { rating: 'Rating must be 1-5' } } } });
    show();
    expect(await screen.findByText('Ticket ST-ABC123: Refund not received')).toBeInTheDocument();
    expect(screen.getByText('Acme Corp')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send rating' }));
    expect(await screen.findByText('Pick 1 to 5 stars.')).toBeInTheDocument();
    expect(api.to(`POST ${LINK}`)).toHaveLength(0);
    expect(screen.getByLabelText('1 star')).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText('4 stars'));
    fireEvent.change(screen.getByLabelText('Anything to add? (optional)'), { target: { value: ' Quick answer ' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send rating' }));
    expect(await screen.findByText('Rating must be 1-5')).toBeInTheDocument();
    api.set(`POST ${LINK}`, { status: 503, body: { error: 'Try again in a minute' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send rating' }));
    expect(await screen.findByText('Try again in a minute')).toBeInTheDocument();
    api.set(`POST ${LINK}`, { ok: true });
    await userEvent.click(screen.getByRole('button', { name: 'Send rating' }));
    expect(await screen.findByText('Thank you! Your rating was sent.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Send rating' })).not.toBeInTheDocument();
    expect(api.to(`POST ${LINK}`).at(-1)?.body).toEqual({ rating: 4, comment: 'Quick answer' });
  });

  it('says when the ticket is rated or open again', async () => {
    mockApi({ [`GET ${LINK}`]: answer({ rated: true, subject: null }) });
    const first = show();
    expect(await screen.findByText('This ticket is already rated. Thank you!')).toBeInTheDocument();
    expect(screen.getByText('Ticket ST-ABC123')).toBeInTheDocument();
    first.unmount();
    mockApi({ [`GET ${LINK}`]: answer({ open: true }) });
    show();
    expect(await screen.findByText('This ticket is open again. You can rate it when it is closed.')).toBeInTheDocument();
  });

  it.each([
    [{ status: 410, body: { error: 'Used', status: 'used' } }, 'This ticket is already rated. Thank you!'],
    [{ status: 410, body: { error: 'Expired', status: 'expired' } }, 'This link has expired.'],
    [{ status: 404, body: null }, 'This link is not valid.'],
    [{ status: 500, body: { error: 'Down' } }, 'This page could not be opened. Please try again in a moment.'],
    [() => { throw new TypeError('Failed to fetch'); }, 'This page could not be opened. Please try again in a moment.'],
  ])('says why a link does not open (%#)', async (reply, text) => {
    mockApi({ [`GET ${LINK}`]: reply });
    show();
    expect(await screen.findByText(text)).toBeInTheDocument();
  });
});

describe('The help page', () => {
  const BASE = '/api/public/o/acme/support';
  const info = { org: 'Acme Corp', extras: [], chatWelcome: 'Hi! How can we help?', files: { maxMb: 10, screenshots: 5 }, problem: { categories: [{ value: 'BUG', label: 'Bug' }], question: "What's going on?", hint: 'At least 10 characters.', minLength: 10 } };
  const faq = { id: 'q1', question: 'How do refunds work?', answer: 'Within 5 days.', topic: 'Payments' };
  const faqs = { items: [faq, { ...faq, id: 'q2', question: 'Where are you?', topic: null }], categories: [{ value: 'payments', label: 'Payments' }, { value: 'visits', label: 'Visits' }], audiences: [{ value: 'customers', label: 'Customers' }] };
  const show = () => render(<PublicPage page={{ kind: 'help', org: 'acme' }} />);
  const tab = async (name: string) => userEvent.click(await screen.findByRole('tab', { name }));

  it('says when it is closed, and offers another try when it fails', async () => {
    const api = mockApi({});
    show().unmount();
    show();
    expect(await screen.findByText('This help page is not open.')).toBeInTheDocument();
    api.set(`GET ${BASE}`, { status: 500, body: { error: 'Help is down' } });
    show();
    expect(await screen.findByText('Help is down')).toBeInTheDocument();
  });

  it('searches the FAQs by words, readers and category, and leads to the question form', async () => {
    const api = mockApi({ [`GET ${BASE}`]: info, [`GET ${BASE}/faqs`]: faqs });
    show();
    expect(await screen.findByText('Acme Corp help')).toBeInTheDocument();
    await userEvent.click(await screen.findByText('How do refunds work?'));
    expect(screen.getAllByText('Within 5 days.')[0]).toBeVisible();
    const last = () => api.to(`GET ${BASE}/faqs`).at(-1)!.query;
    await userEvent.click(within(screen.getByRole('group', { name: 'Categories' })).getByRole('button', { name: 'Visits' }));
    await waitFor(() => expect(last().get('category')).toBe('visits'));
    await userEvent.click(within(await screen.findByRole('group', { name: 'For' })).getByRole('button', { name: 'Customers' }));
    await waitFor(() => expect([last().get('audience'), last().get('category')]).toEqual(['customers', null]));
    api.set(`GET ${BASE}/faqs`, { items: [], categories: [], audiences: [] });
    fireEvent.change(screen.getByLabelText('Search the FAQs'), { target: { value: 'parking' } });
    expect(await screen.findByText('No FAQs match.')).toBeInTheDocument();
    expect(last().get('q')).toBe('parking');
    await userEvent.click(screen.getByRole('button', { name: 'Not answered here? Ask us' }));
    expect(screen.getByLabelText('Your question')).toBeInTheDocument();
  });

  it('keeps the category choice while its list has one category, and shows a failed list', async () => {
    const api = mockApi({ [`GET ${BASE}`]: info, [`GET ${BASE}/faqs`]: faqs });
    show();
    await screen.findByText('Where are you?');
    api.set(`GET ${BASE}/faqs`, { ...faqs, categories: [faqs.categories[0]] });
    await userEvent.click(within(screen.getByRole('group', { name: 'Categories' })).getByRole('button', { name: 'Payments' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Visits' })).not.toBeInTheDocument());
    api.set(`GET ${BASE}/faqs`, { status: 500, body: { error: 'FAQs are down' } });
    await userEvent.click(within(screen.getByRole('group', { name: 'Categories' })).getByRole('button', { name: 'All' }));
    expect(await screen.findByText('FAQs are down')).toBeInTheDocument();
  });

  it('opens an article and goes back', async () => {
    const api = mockApi({
      [`GET ${BASE}`]: info,
      [`GET ${BASE}/faqs`]: faqs,
      [`GET ${BASE}/articles`]: { status: 500, body: { error: 'Articles are down' } },
      [`GET ${BASE}/articles/a1`]: { status: 404, body: { error: 'This article is gone' } },
    });
    show();
    await tab('Articles');
    expect(await screen.findByText('Articles are down')).toBeInTheDocument();
    api.set(`GET ${BASE}/articles`, { items: [{ id: 'a1', title: 'Getting started', category: 'Basics', updatedAt: '2026-12-10T10:00:00Z' }] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await userEvent.click(await screen.findByText('Getting started'));
    expect(await screen.findByText('This article is gone')).toBeInTheDocument();
    api.set(`GET ${BASE}/articles/a1`, { title: 'Getting started', body: 'Open the app.', updatedAt: '2026-12-10T10:00:00Z' });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Open the app.')).toBeInTheDocument();
    expect(screen.getByText(`Updated ${formatDateTime('2026-12-10T10:00:00Z')}`)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '← All articles' }));
    api.set(`GET ${BASE}/articles`, { items: [] });
    fireEvent.change(await screen.findByLabelText('Search the articles'), { target: { value: 'zzz' } });
    expect(await screen.findByText('No articles match.')).toBeInTheDocument();
    expect(api.to(`GET ${BASE}/articles`).at(-1)?.query.get('q')).toBe('zzz');
  });

  it('takes a question, with the hidden box empty', async () => {
    const api = mockApi({ [`GET ${BASE}`]: info, [`GET ${BASE}/faqs`]: faqs, [`POST ${BASE}/questions`]: { message: 'We will answer by email.' } });
    show();
    await tab('Ask a question');
    await userEvent.click(screen.getByRole('button', { name: 'Send question' }));
    expect(await screen.findByText('Question is required')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Your question'), { target: { value: 'Do you open on Sunday?' } });
    fireEvent.change(screen.getByLabelText('Email, for the answer'), { target: { value: 'asha@example.com' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send question' }));
    expect(await screen.findByText('We will answer by email.')).toBeInTheDocument();
    expect(api.to(`POST ${BASE}/questions`)[0]?.body).toEqual({ question: 'Do you open on Sunday?', email: 'asha@example.com', website: '' });
  });

  it('asks a sum when Settings say so, and a new one after a try that failed', async () => {
    const POST = `POST ${BASE}/questions`;
    const SUM = `GET ${BASE}/sum`;
    const api = mockApi({
      [`GET ${BASE}`]: { ...info, sum: true }, [`GET ${BASE}/faqs`]: faqs, [SUM]: { status: 500, body: { error: 'No sum now' } },
      [POST]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { sumAnswer: 'That is not the sum. Try the new one.' } } },
    });
    show();
    await tab('Ask a question');
    expect(await screen.findByText('No sum now')).toBeInTheDocument();
    api.set(SUM, { id: 'one', question: 'How much is 3 plus 4?' });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    fireEvent.change(await screen.findByLabelText('How much is 3 plus 4?'), { target: { value: '' } });
    fireEvent.change(screen.getByLabelText('Your question'), { target: { value: 'Do you open on Sunday?' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send question' }));
    expect(await screen.findByText('Answer the sum')).toBeInTheDocument();
    api.set(SUM, { id: 'two', question: 'How much is 2 plus 2?' });
    fireEvent.change(screen.getByLabelText('How much is 3 plus 4?'), { target: { value: '8' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send question' }));
    expect(await screen.findByLabelText('How much is 2 plus 2?')).toHaveValue('');
    expect(screen.getByText('That is not the sum. Try the new one.')).toBeInTheDocument();
    api.set(POST, { message: 'We will answer by email.' });
    fireEvent.change(screen.getByLabelText('How much is 2 plus 2?'), { target: { value: '4' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send question' }));
    expect(await screen.findByText('We will answer by email.')).toBeInTheDocument();
    expect(api.to(POST).map((c) => c.body)).toEqual([expect.objectContaining({ sum: 'one', sumAnswer: '8' }), expect.objectContaining({ sum: 'two', sumAnswer: '4' })]);
  });

  it('takes a problem with the questions from Settings, and shows what is refused', async () => {
    const POST = `POST ${BASE}/problems`;
    const api = mockApi({ [`GET ${BASE}`]: info, [`GET ${BASE}/faqs`]: faqs, [POST]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { email: 'Use your own email' } } } });
    show();
    await tab('Report a problem');
    expect(screen.getByText("What's going on?")).toBeInTheDocument();
    expect(screen.getByText('At least 10 characters.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Your name'), { target: { value: 'Asha' } });
    fireEvent.change(screen.getByLabelText('What happened'), { target: { value: 'The map does not load' } });
    await userEvent.click(screen.getByLabelText('What is it about'));
    await userEvent.click(screen.getByRole('option', { name: 'Bug' }));
    fireEvent.change(screen.getByLabelText('Website'), { target: { value: 'https://spam.example.com' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send report' }));
    expect(await screen.findByText('Use your own email')).toBeInTheDocument();
    api.set(POST, () => { throw new TypeError('Failed to fetch'); });
    await userEvent.click(screen.getByRole('button', { name: 'Send report' }));
    expect(await screen.findByText('Failed to fetch')).toBeInTheDocument();
    api.set(POST, { message: 'Thank you.', reference: 'RPT-000001' });
    await userEvent.click(screen.getByRole('button', { name: 'Send report' }));
    expect(await screen.findByText('Thank you. Your reference is RPT-000001.')).toBeInTheDocument();
    expect(api.to(POST)[0]?.body).toEqual({ reporter: 'Asha', email: '', category: 'BUG', message: 'The map does not load', website: 'https://spam.example.com' });
  });

  it('asks for a call, with the best time as an instant', async () => {
    const POST = `POST ${BASE}/callbacks`;
    const api = mockApi({ [`GET ${BASE}`]: info, [`GET ${BASE}/faqs`]: faqs, [POST]: { message: 'We will call you.', reference: 'CB-1' } });
    show();
    await tab('Get a call');
    fireEvent.change(screen.getByLabelText('Your name'), { target: { value: 'Ravi' } });
    fireEvent.change(screen.getByLabelText('Phone'), { target: { value: '+919800000000' } });
    fireEvent.change(screen.getByLabelText('Best time (optional)'), { target: { value: '2026-12-11T15:00' } });
    await userEvent.click(screen.getByRole('button', { name: 'Ask for a call' }));
    expect(await screen.findByText('We will call you. Your reference is CB-1.')).toBeInTheDocument();
    expect(api.to(POST)[0]?.body).toMatchObject({ name: 'Ravi', preferredTime: new Date('2026-12-11T15:00').toISOString() });
  });

  it('offers only what Settings adds, whatever the address asks for', async () => {
    window.history.replaceState(null, '', '/help/acme?tab=chat');
    mockApi({ [`GET ${BASE}`]: { ...info, extras: ['tickets'] }, [`GET ${BASE}/faqs`]: faqs });
    show();
    expect(await screen.findByRole('tab', { name: 'My tickets' })).toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: 'Live chat' })).not.toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: 'Urgent help' })).not.toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'FAQs' })).toHaveAttribute('aria-selected', 'true');
  });

  it('opens the learning videos from the address when Settings offers them', async () => {
    window.history.replaceState(null, '', '/help/acme?tab=learnings');
    mockApi({
      [`GET ${BASE}`]: { ...info, extras: ['learnings'] }, [`GET ${BASE}/faqs`]: faqs,
      [`GET ${BASE}/learnings`]: { items: [], total: 0, hasMore: false, topics: [], rules: { comments: true, share: true, save: true, rating: true } },
    });
    show();
    expect(await screen.findByRole('tab', { name: 'Learning videos' })).toHaveAttribute('aria-selected', 'true');
    expect(await screen.findByText('No videos match.')).toBeInTheDocument();
  });

  it('emails a customer the link to their tickets', async () => {
    const POST = `POST ${BASE}/tickets/link`;
    const api = mockApi({ [`GET ${BASE}`]: { ...info, extras: ['tickets'] }, [`GET ${BASE}/faqs`]: faqs, [POST]: { message: 'If we know this address, the link is on its way.' } });
    show();
    await tab('My tickets');
    await userEvent.click(screen.getByRole('button', { name: 'Email me the link' }));
    expect(await screen.findByText('Enter your email')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Your email'), { target: { value: 'asha@example.com' } });
    await userEvent.click(screen.getByRole('button', { name: 'Email me the link' }));
    expect(await screen.findByText('If we know this address, the link is on its way.')).toBeInTheDocument();
    expect(api.to(POST)[0]?.body).toEqual({ email: 'asha@example.com', website: '' });
  });
});

describe('Urgent help', () => {
  const BASE = '/api/public/o/acme/support';
  const POST = `POST ${BASE}/sos`;
  const info = { org: 'Acme Corp', extras: ['sos'], chatWelcome: 'Hi!', files: { maxMb: 10, screenshots: 5 }, problem: { categories: [], question: '', hint: '', minLength: 10 } };
  const open = () => {
    window.history.replaceState(null, '', '/help/acme?tab=sos');
    return render(<PublicPage page={{ kind: 'help', org: 'acme' }} />);
  };
  const locateWith = (find: unknown) => Object.defineProperty(window.navigator, 'geolocation', { configurable: true, value: find && { getCurrentPosition: find } });

  it('asks for a way to reach the person, and sends where they are', async () => {
    const api = mockApi({ [`GET ${BASE}`]: info, [POST]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { latitude: 'This location is not valid' } } } });
    locateWith((found: (p: object) => void) => found({ coords: { latitude: 26.8, longitude: 80.9 } }));
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Send the alert' }));
    expect(await screen.findByText('Enter a phone number, so we can reach you')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Phone'), { target: { value: '+919800000000' } });
    await userEvent.click(screen.getByRole('button', { name: 'Add my location' }));
    expect(screen.getByText('Your location goes with the alert.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send the alert' }));
    expect(await screen.findByText(/This location is not valid/)).toBeInTheDocument();
    expect(api.to(POST)[0]?.body).toMatchObject({ phone: '+919800000000', latitude: 26.8, longitude: 80.9 });
    await userEvent.click(screen.getByRole('button', { name: 'Take it off' }));
    api.set(POST, { message: 'We got your alert.', reference: 'SOS-1' });
    await userEvent.click(screen.getByRole('button', { name: 'Send the alert' }));
    expect(await screen.findByText('We got your alert. Your reference is SOS-1.')).toBeInTheDocument();
    expect(api.to(POST)[1]?.body).not.toHaveProperty('latitude');
  });

  it.each([
    ['refuses', (_: unknown, refuse: () => void) => refuse()],
    ['has no location', undefined],
  ])('asks for the place in words when the browser %s', async (_, find) => {
    mockApi({ [`GET ${BASE}`]: info });
    locateWith(find);
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Add my location' }));
    expect(await screen.findByText('Your browser did not share your location. Please write where you are.')).toBeInTheDocument();
  });
});
