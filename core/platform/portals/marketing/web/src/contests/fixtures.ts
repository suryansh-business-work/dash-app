/** A contest with people, winners and its public view, for the page tests. */
import { newContest, newQuestion, type Contest, type Detail, type Entry, type Figure, type Place, type Published } from './api.ts';
import type { PublicContest, View } from './public/api.ts';

export const question = { ...newQuestion(), id: 'q1', text: 'Where is Assam?', options: [{ id: 'o1', text: 'India', image: '' }, { id: 'o2', text: 'Peru', image: '' }], explain: 'In the north-east.' };
export const second = { ...newQuestion(), id: 'q2', text: 'Best water?', options: [{ id: 'o1', text: '60 °C', image: '' }, { id: 'o2', text: '95 °C', image: '' }], correct: 1, points: 5 };

export const contest = (more: Partial<Contest> = {}): Contest => ({
  ...newContest(), id: 'c1', rev: 4, name: 'Tea quiz', status: 'on', state: 'live', can: ['pause', 'end', 'cancel'], entries: 0, published: null, createdAt: '2026-12-01T10:00:00Z',
  questions: [question, second], rewards: [{ from: 1, to: 1, title: 'A teapot', about: '' }], ...more,
});

export const place = (more: Partial<Place> = {}): Place => ({ rank: 1, who: 'e1', name: 'Asha Rao', shown: 'A. R.', email: 'asha@example.com', score: 15, reward: 'A teapot', given: false, givenBy: '', ...more });
export const published = (more: Partial<Published> = {}): Published => ({
  id: 'p1', about: 'contest:c1', title: 'Tea quiz', version: 1, reason: '', rows: [place(), place({ rank: 2, who: 'e2', name: 'Ben Das', email: '', reward: '' })], by: 'owner@acme.com', createdAt: '2026-12-18T10:00:00Z', ...more,
});
export const figure = (more: Partial<Figure> = {}): Figure => ({
  question: 'q1', text: 'Where is Assam?', answers: 4, options: [{ id: 'o1', text: 'India', count: 3, percent: 75, stars: 0 }, { id: 'o2', text: 'Peru', count: 1, percent: 25, stars: 0 }], ...more,
});
export const detail = (c = contest(), more: Partial<Detail> = {}): Detail => ({
  contest: c, people: { in: 4, done: 3, unconfirmed: 1, out: 0, inDraw: null }, figures: [figure()], standing: [place()], versions: [], ...more,
});
export const entry = (more: Partial<Entry> = {}): Entry => ({
  id: 'acme:c1:e1', email: 'asha@example.com', name: 'Asha Rao', shown: 'A. R.', consent: 'I agree.', news: true, score: 10, done: true, startedAt: '2026-12-18T10:00:00Z', answeredAt: '2026-12-18T10:01:05Z',
  seconds: 65, out: '', answers: [{ question: 'Where is Assam?', said: 'India', right: true }, { question: 'Best water?', said: '60 °C', right: false }], ...more,
});

export const open = (more: Partial<PublicContest> = {}): PublicContest => ({
  id: 'c1', name: 'Tea quiz', about: 'How well do you know tea?', rules: 'One entry each.', kind: 'quiz', state: 'live', startsAt: null, endsAt: '2026-12-31T10:00:00Z', questions: null, asks: 2, scale: 5,
  winner: 'score', winners: 3, rewards: [{ from: 1, to: 1, title: 'A teapot', about: 'Blue' }, { from: 2, to: 3, title: 'A cup', about: '' }], results: 'after', reveal: 'each', consent: 'I agree.', news: 'Tell me of new teas.',
  checkEmail: true, thanks: '', ...more,
});
export const asks = [question, second].map(({ id, text, options, points }) => ({ id, text, options, points }));
export const view = (more: Partial<View> = {}): View => ({ org: 'Acme', contest: open(), entry: null, figures: [], best: [], place: null, published: null, ...more });
