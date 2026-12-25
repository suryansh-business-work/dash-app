import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { complaintSchema, heardSchema } from '../Complaints.tsx';
import { custom } from '../custom.tsx';
import { connectSchema } from '../Places.tsx';
import { importSchema, replySchema, reviewRulesSchema, writtenSchema } from '../Reviews.tsx';
import { answer, API, click, list, M, open, pick, rec, refused, type } from './fixtures.tsx';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null }));

const shop = rec('p1', { name: 'Hazratganj' });
const places = { [`GET ${M}/places`]: list(shop) };
const mei = rec('r1', { author: 'Mei', rating: 2, text: 'Cold tea', at: '2026-12-20T10:00:00Z', origin: 'google', status: 'new' }, { place: 'Hazratganj' });
const reviews = (status: string, ...items: ReturnType<typeof rec>[]) => ({ [`GET ${M}/reviews`]: ({ query }: { query: URLSearchParams }) => list(...(query.get('f.status') === status ? items : [])) });
const staff = { 'GET /api/o/acme/staff': { items: [{ email: 'asha@acme.com', name: 'Asha Rao', role: 'member' }] } };
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('reviews to answer', () => {
  it('are answered on Google after a person approved the draft of the AI', async () => {
    expect(checkForm(replySchema, { text: ' ' }).errors).toEqual({ text: 'Write the answer.' });
    const { api } = open(custom.reviews!, 'reviews', { ...places, ...reviews('new', mei), [`POST ${API}/reviews/one/r1/suggest`]: refused('The AI is away.'), [`POST ${API}/reviews/one/r1/reply`]: refused('Google refused it.', 502) });
    expect(await screen.findByText(/^Hazratganj · .* · Cold tea$/)).toBeInTheDocument();
    await click('Answer Mei');
    await click('Let AI write a draft');
    expect(await screen.findByText('The AI is away.')).toBeInTheDocument();
    api.set(`POST ${API}/reviews/one/r1/suggest`, rec('r1', { draft: 'We are sorry, Mei.', draftBy: 'ai' }));
    await click('Let AI write a draft');
    expect(await screen.findByText(/AI wrote this draft/)).toBeInTheDocument();
    expect(screen.getByLabelText(/^Answer\s\*/)).toHaveValue('We are sorry, Mei.');
    expect(api.to(`POST ${API}/reviews/one/r1/reply`)).toHaveLength(0);
    await click('Approve and send');
    expect(await screen.findByText('Google refused it.')).toBeInTheDocument();
    api.set(`POST ${API}/reviews/one/r1/reply`, rec('r1', {}));
    await click('Approve and send');
    expect(await screen.findByText('Answered on Google.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/reviews/one/r1/reply`)[1]!.body).toEqual({ text: 'We are sorry, Mei.' });
    await closed();
  });

  it('show what went wrong, are kept as a draft, answered here, or closed', async () => {
    const paper = rec('r2', { author: 'Bo', rating: 5, at: '2026-12-21T10:00:00Z', origin: 'hand', status: 'failed', draft: 'Thanks', draftBy: 'person', problem: 'Google was away.' });
    const { api } = open(custom.reviews!, 'reviews', { ...places, ...reviews('failed', paper), [`POST ${API}/reviews/one/r2/draft`]: refused('Try again.'), [`POST ${API}/reviews/one/r2/reply`]: paper, [`POST ${API}/reviews/one/r2/close`]: refused('Not now.') }, 'member');
    expect(await screen.findByText('Google was away.')).toBeInTheDocument();
    await click('Answer Bo');
    expect(await screen.findByText('No words, only stars.')).toBeInTheDocument();
    await click('Keep as a draft');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    api.set(`POST ${API}/reviews/one/r2/draft`, paper);
    await click('Keep as a draft');
    expect(await screen.findByText('Draft kept.')).toBeInTheDocument();
    await closed();
    await click('Answer Bo');
    await click('Save the answer');
    expect(await screen.findByText('Answer saved.')).toBeInTheDocument();
    await closed();
    await click('Close Bo without an answer');
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    api.set(`POST ${API}/reviews/one/r2/close`, paper);
    await click('Close Bo without an answer');
    expect(await screen.findByText('Closed.')).toBeInTheDocument();
  });

  it('are written down by hand', async () => {
    expect(checkForm(writtenSchema, { place: '', stars: '6', day: '' }).errors).toEqual({ place: 'Choose the place.', stars: 'Choose 1 to 5.', day: 'Choose the day.' });
    const { api } = open(custom.reviews!, 'reviews', { ...places, ...reviews(''), [`POST ${API}/reviews/written`]: refused('Try again.') });
    await click('Write one down');
    await pick(/^Place/, 'Hazratganj');
    await pick(/^Stars/, '4 of 5');
    type('Written by', 'Ann');
    type(/^Written on/, '2026-12-20');
    await click('Save');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    api.set(`POST ${API}/reviews/written`, { added: 1 });
    await click('Save');
    expect(await screen.findByText('Review saved.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/reviews/written`)[1]!.body).toEqual({ place: 'p1', author: 'Ann', stars: 4, text: '', day: '2026-12-20' });
    await closed();
  });

  it('come in from a file, naming the rows that are wrong', async () => {
    expect(checkForm(importSchema, { place: 'p1', csv: ' ' }).errors).toEqual({ csv: 'Choose a file or paste the rows.' });
    const { api } = open(custom.reviews!, 'reviews', { ...places, ...reviews(''), [`POST ${API}/reviews/import`]: { added: 1, known: 0, problems: [{ row: 3, why: 'Use 1 to 5 stars.' }] } });
    await click('Bring in a file');
    await pick(/^Place/, 'Hazratganj');
    const csv = 'name,stars,review,date\nAnn,5,Nice,2026-12-01';
    fireEvent.change(screen.getByLabelText('CSV file'), { target: { files: [new File([csv], 'r.csv', { type: 'text/csv' })] } });
    await waitFor(() => expect(screen.getByLabelText(/^Rows/)).toHaveValue(csv));
    await click('Bring in');
    expect(await screen.findByText('Row 3: Use 1 to 5 stars.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/reviews/import`)[0]!.body).toEqual({ place: 'p1', csv });
    api.set(`POST ${API}/reviews/import`, { added: 0, known: 1, problems: [] });
    await click('Bring in');
    expect(await screen.findByText('0 new, 1 known already.')).toBeInTheDocument();
    await closed();
  });
});

describe('what guests say', () => {
  const figures = {
    reviews: 3, average: 3.67, answered: 1, stars: [0, 1, 0, 1, 1], feelings: { positive: 2, negative: 1 }, themes: [{ theme: 'staff', reviews: 2, positive: 1, mixed: 0, negative: 1 }],
    months: [{ month: '2026-11', reviews: 0, average: null }, { month: '2026-12', reviews: 3, average: 3.67 }],
    places: [{ id: 'p1', name: 'Hazratganj', reviews: 3, average: 3.67, toAnswer: 2, complaints: 1 }, { id: 'p2', name: 'Gomti Nagar', reviews: 0, average: null, toAnswer: 0, complaints: 0 }],
  };

  it('is counted by month, place and theme, and sorted by AI on a button', async () => {
    const { api } = open(custom.reviews!, 'reviews?selectedtab=figures', { ...places, [`GET ${API}/reviews/figures`]: figures, [`POST ${API}/reviews/sort`]: refused('The AI is away.') });
    expect(await screen.findByText('33%')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'What they write about' })).toHaveTextContent('Staff');
    expect(screen.getByRole('table', { name: 'Places' })).toHaveTextContent('Gomti Nagar0—00');
    await click('Let AI sort them');
    expect(await screen.findByText('The AI is away.')).toBeInTheDocument();
    api.set(`POST ${API}/reviews/sort`, { sorted: 30, left: 12 });
    await click('Let AI sort them');
    expect(await screen.findByRole('button', { name: 'Let AI sort 12 more' })).toBeInTheDocument();
    api.set(`GET ${API}/reviews/figures`, { ...figures, reviews: 0, average: null, places: [] });
    await pick('Place', 'Hazratganj');
    await pick('Time', '3 months');
    expect(await screen.findByText('No review in this time.')).toBeInTheDocument();
    expect(Object.fromEntries(api.to(`GET ${API}/reviews/figures`).at(-1)!.query)).toEqual({ place: 'p1', months: '3' });
  });
});

describe('the rules of reviews', () => {
  const now = { lowStars: 2, dueDays: 3, owner: '', tone: '', savedAt: '', savedBy: '' };

  it('are changed by owners', async () => {
    expect(checkForm(reviewRulesSchema, { ...now, lowStars: '5', dueDays: '' }).errors).toEqual({ lowStars: 'Use 0 to 4.', dueDays: 'Use 1 to 60.' });
    const { api } = open(custom.reviews!, 'reviews?selectedtab=rules', { ...staff, [`GET ${API}/reviews/rules`]: now, [`PUT ${API}/reviews/rules`]: refused('Try again.') });
    expect(await screen.findByLabelText(/^A complaint from/)).toHaveValue(2);
    type(/^Days to solve/, '5');
    await click('Save');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    api.set(`PUT ${API}/reviews/rules`, now);
    await click('Save');
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/reviews/rules`)[1]!.body).toEqual({ lowStars: 2, dueDays: 5, owner: '', tone: '' });
  });

  it('are only read by members', async () => {
    open(custom.reviews!, 'reviews?selectedtab=rules', { ...staff, [`GET ${API}/reviews/rules`]: now }, 'member');
    expect(await screen.findByText('Only owners and admins change these.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
  });
});

describe('complaints', () => {
  const late = rec('k1', { title: 'Cold tea', text: 'The tea was cold.', name: 'Mei', rating: 2, due: '2020-01-05', status: 'working', owner: 'asha@acme.com' }, { place: 'Hazratganj' });
  const next = rec('k2', { title: 'Loud', text: 'Too loud.', due: '2099-01-05', status: 'new' }, { place: 'Hazratganj' });
  const all = { ...places, ...staff, [`GET ${M}/complaints`]: ({ query }: { query: URLSearchParams }) => list(query.get('f.status') === 'new' ? next : late) };

  it('are taken care of, the first due on top', async () => {
    expect(checkForm(complaintSchema, { status: 'solved', due: '', outcome: '' }).errors).toEqual({ due: 'Choose the day.', outcome: 'Write what was done.' });
    expect(checkForm(complaintSchema, { status: 'working', due: '2026-12-24' }).errors).toEqual({});
    const { api } = open(custom.complaints!, 'complaints', { ...all, [`POST ${API}/complaints/k1`]: refused('Try again.') }, 'member');
    await screen.findByText('Late');
    await screen.findByText(/Nobody takes care of it/);
    expect(screen.getAllByRole('listitem').map((l) => l.textContent)).toEqual([expect.stringContaining('2 of 5 · asha@acme.com · due 2020-01-05'), expect.stringContaining('due 2099-01-05')]);
    await click('Open Cold tea');
    expect(await screen.findByText('Hazratganj · Mei')).toBeInTheDocument();
    await pick('Status', 'Solved');
    type(/^What was done/, 'New tea, no charge.');
    await click('Save');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    api.set(`POST ${API}/complaints/k1`, late);
    await click('Save');
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/complaints/k1`)[1]!.body).toEqual({ status: 'solved', owner: 'asha@acme.com', due: '2020-01-05', outcome: 'New tea, no charge.' });
    await closed();
  });

  it('are written down by the team', async () => {
    expect(checkForm(heardSchema, {}).errors).toEqual({ place: 'Choose the place.', text: 'Write what happened.' });
    const { api } = open(custom.complaints!, 'complaints', { ...all, [`POST ${API}/complaints`]: refused('Try again.') });
    await click('Write one down');
    await pick(/^Place/, 'Hazratganj');
    type(/^What happened/, 'Waited an hour.');
    await click('Save');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    api.set(`POST ${API}/complaints`, late);
    await click('Save');
    expect(await screen.findByText('Complaint saved.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/complaints`)[1]!.body).toEqual({ place: 'p1', text: 'Waited an hour.', name: '', phone: '' });
    await closed();
  });
});

describe('review links', () => {
  const link = { id: 'l1', name: 'Table 1', code: 'ABCDEFGH23', active: true, place: 'Hazratganj', google: 'https://g.page/r/x/review', counts: { scans: 12, stars: 9, google: 7, private: 1 } };
  const links = [link, { ...link, id: 'l2', name: 'Bill', google: '' }, { ...link, id: 'l3', name: 'Old', active: false, place: null }];

  it('show how often they were opened, and are copied', async () => {
    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    open(custom['review-links']!, 'review-links', { [`GET ${API}/review-links`]: { links } });
    expect(await screen.findByRole('row', { name: /^Table 1 Hazratganj Google and you 12 9 7 1/ })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /^Bill .* no Google page yet/ })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /^Old — Not in use/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Copy the link of Old' })).toBeDisabled();
    await click('Copy the link of Table 1');
    expect(await screen.findByText('Link copied.')).toBeInTheDocument();
    expect(writeText).toHaveBeenCalledWith('http://localhost:3000/r/acme/ABCDEFGH23');
    Reflect.deleteProperty(navigator, 'clipboard');
  });

  it('are printed as QR codes', async () => {
    const print = vi.spyOn(window, 'print').mockImplementation(() => undefined);
    const { api } = open(custom['review-links']!, 'review-links', { [`GET ${API}/review-links`]: { links } });
    await click('QR codes');
    expect(await screen.findByRole('group', { name: 'Table 1' })).toBeInTheDocument();
    expect(screen.queryByRole('group', { name: 'Old' })).not.toBeInTheDocument();
    await click('Print');
    expect(print).toHaveBeenCalled();
    api.set(`GET ${API}/review-links`, { links: [] });
    await click('Back to the links');
    await screen.findByRole('tab', { name: 'How they do' });
  });

  it('say when none is in use', async () => {
    open(custom['review-links']!, 'review-links/codes', { [`GET ${API}/review-links`]: { links: [] } });
    expect(await screen.findByText('No link is in use.')).toBeInTheDocument();
  });
});

describe('places on Google', () => {
  const tied = rec('p2', { name: 'Gomti Nagar', googleLocation: 'locations/2', googleName: 'Acme Gomti', readAt: '2026-12-20T10:00:00Z' });
  const all = { [`GET ${M}/places`]: list(shop, tied, rec('p3', { name: 'Aliganj', googlePlace: 'ChIJ1' })) };

  it('are connected by owners', async () => {
    expect(checkForm(connectSchema, { location: '' }).errors).toEqual({ location: 'Choose the place at Google.' });
    const { api } = open(custom.places!, 'places?selectedtab=google', { ...all, [`GET ${API}/google/places`]: { locations: [{ location: 'locations/1', name: 'Acme', address: 'MG Road' }] }, [`POST ${API}/places/p1/google`]: refused('Try again.') });
    expect(await screen.findByText('No Google page yet')).toBeInTheDocument();
    expect(screen.getByText(/Its reviews are not read here/)).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: 'Connect to Google' })[0]!);
    await waitFor(() => expect(screen.getByRole('button', { name: 'Connect' })).toBeEnabled());
    await pick(/^Place at Google/, 'Acme, MG Road');
    await click('Connect');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    api.set(`POST ${API}/places/p1/google`, shop);
    await click('Connect');
    expect(await screen.findByText(/^Connected\. /)).toBeInTheDocument();
    expect(api.to(`POST ${API}/places/p1/google`)[1]!.body).toEqual({ location: 'locations/1' });
    await closed();
  });

  it('say what is missing at Google', async () => {
    const { api } = open(custom.places!, 'places?selectedtab=google', { ...all, [`GET ${API}/google/places`]: refused('Google is not connected.') });
    fireEvent.click((await screen.findAllByRole('button', { name: 'Connect to Google' }))[0]!);
    expect(await screen.findByText(/^Google is not connected\. An owner connects/)).toBeInTheDocument();
    await click('Cancel');
    await closed();
    api.set(`GET ${API}/google/places`, { locations: [] });
    fireEvent.click(screen.getAllByRole('button', { name: 'Connect to Google' })[0]!);
    expect(await screen.findByText(/has no places/)).toBeInTheDocument();
  });

  it('are read at once and let go', async () => {
    const { api } = open(custom.places!, 'places?selectedtab=google', { ...all, [`POST ${API}/places/p2/read`]: refused('Google is away.'), [`POST ${API}/places/p2/google`]: tied });
    await click('Read now');
    expect(await screen.findByText('Google is away.')).toBeInTheDocument();
    api.set(`POST ${API}/places/p2/read`, { changed: 1 });
    await click('Read now');
    expect(await screen.findByText('The reviews are up to date.')).toBeInTheDocument();
    await click('Disconnect');
    await answer('Cancel');
    await closed();
    await click('Disconnect');
    await answer('Disconnect');
    expect(await screen.findByText('Disconnected.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/places/p2/google`).map((c) => c.body)).toEqual([{ location: '' }]);
  });

  it('are only read by members', async () => {
    open(custom.places!, 'places?selectedtab=google', all, 'member');
    expect(await screen.findByRole('button', { name: 'Read now' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /onnect/ })).not.toBeInTheDocument();
  });
});
