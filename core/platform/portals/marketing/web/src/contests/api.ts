/** Contests on the server (`/api/o/:org/contests…`) and the shapes it answers with. */
import { orgApi, request } from '@dashapp/platform-ui';

export type Choice = { id: string; text: string; image: string };
export type Question = { id: string; text: string; options: Choice[]; correct: number; points: number; explain: string };
export type Reward = { from: number; to: number; title: string; about: string };
export type ContestInput = {
  name: string; about: string; rules: string; kind: string; startsAt: string; endsAt: string; questions: Question[]; scale: number;
  winner: string; winners: number; tie: string; drawFrom: number; rewards: Reward[]; results: string; reveal: string; consent: string; news: string;
  checkEmail: boolean; listed: boolean; tellWinners: boolean; maxEntries: number; thanks: string;
};
export type Contest = ContestInput & { id: string; rev: number; status: string; state: string; can: string[]; entries: number; published: number | null; createdAt: string };
export type Template = { id: string; name: string; contest: ContestInput };
export type Place = { rank: number; who: string; name: string; shown: string; email: string; score: number; reward: string; given: boolean; givenBy: string };
export type Published = { id: string; about: string; title: string; version: number; reason: string; rows: Place[]; by: string; createdAt: string };
export type Figure = { question: string; text: string; answers: number; options: Array<{ id: string; text: string; count: number; percent: number; stars: number }> };
export type Detail = {
  contest: Contest; people: { in: number; done: number; unconfirmed: number; out: number; inDraw: number | null };
  figures: Figure[]; standing: Place[]; versions: Published[];
};
export type Entry = {
  id: string; email: string; name: string; shown: string; consent: string; news: boolean; score: number; done: boolean;
  startedAt: string | null; answeredAt: string | null; seconds: number; out: string; answers: Array<{ question: string; said: string; right: boolean }>;
};

export const KINDS: Record<string, string> = { quiz: 'Quiz', poll: 'Poll', vote: 'Vote', rating: 'Rating', draw: 'Prize draw' };
const BY_SCORE = 'The most points win';
const BY_DRAW = 'Winners are drawn by chance';
const NOBODY = 'Nobody wins, only the counts matter';
const BY_OPTION = 'The option people like best wins';
/** How somebody can win, by what it is. */
export const WINS: Record<string, Record<string, string>> = {
  quiz: { score: BY_SCORE, draw: BY_DRAW, none: NOBODY }, poll: { draw: BY_DRAW, none: NOBODY },
  vote: { options: BY_OPTION, none: NOBODY }, rating: { options: BY_OPTION, none: NOBODY }, draw: { draw: BY_DRAW },
};
export const TIES: Record<string, string> = { first: 'Who was done earlier is in front', quick: 'Who needed less time is in front', share: 'They share the place' };
export const RESULTS: Record<string, string> = { after: 'After their own answer', end: 'When it has ended', never: 'Never' };
export const REVEAL: Record<string, string> = { each: 'After each answer', end: 'When it has ended', never: 'Never' };

export const contestsPath = (org: string) => `${orgApi(org)}/contests`;
export const contestPath = (org: string, id: string) => `${contestsPath(org)}/${encodeURIComponent(id)}`;
export const entriesPath = (org: string, id: string) => `${contestPath(org, id)}/entries`;
export const templatesPath = (org: string) => `${orgApi(org)}/contest-templates`;
const templatePath = (org: string, id: string) => `${templatesPath(org)}/${encodeURIComponent(id)}`;

const post = <T>(path: string, body: object = {}) => request<T>(path, { method: 'POST', body });
export const saveContest = (org: string, old: Contest | null, contest: ContestInput) =>
  request<Contest>(old ? contestPath(org, old.id) : contestsPath(org), { method: old ? 'PUT' : 'POST', body: { contest, rev: old?.rev } });
/** start, recall, pause, resume, end, cancel, archive, copy or remove. */
export const act = (org: string, id: string, action: string) => post<Contest>(`${contestPath(org, id)}/${action}`);
export const askContest = (org: string, id: string, reviewer: string, note: string) => post(`${contestPath(org, id)}/ask`, { reviewer, note });
/** Takes somebody out, or back in with an empty reason. */
export const takeOut = (org: string, id: string, entry: string, why: string) => post<Entry>(`${entriesPath(org, id)}/${encodeURIComponent(entry)}/out`, { why });
export const saveTemplate = (org: string, id: string, name: string, contest: ContestInput) =>
  request<Template>(id ? templatePath(org, id) : templatesPath(org), { method: id ? 'PUT' : 'POST', body: { name, contest } });
export const removeTemplate = (org: string, id: string) => post(`${templatePath(org, id)}/remove`);

/** `about` is `contest:<id>` or `board:<board>:<month or year>`. */
export const publish = (org: string, about: string, reason: string) => post<Published>(`${orgApi(org)}/contest-results/publish`, { about, reason });
export const askPublish = (org: string, about: string, reason: string, reviewer: string) => post(`${orgApi(org)}/contest-results/ask`, { about, reason, reviewer });
export const markGiven = (org: string, about: string, who: string, given: boolean) => post<Published>(`${orgApi(org)}/contest-results/given`, { about, who, given });

/** What the state is called elsewhere in Marketing. */
export const shownState = (state: string) => (state === 'waiting' ? 'pending-approval' : state);
/** The address people open; `rest` is a contest's id or `board/<id>`. */
export const publicLink = (org: string, rest = '') => `${window.location.origin}/c/${org}${rest && `/${rest}`}`;

export const newChoice = (text = ''): Choice => ({ id: '', text, image: '' });
export const newQuestion = (): Question => ({ id: '', text: '', options: [newChoice(), newChoice()], correct: 0, points: 10, explain: '' });
export const newReward = (): Reward => ({ from: 1, to: 1, title: '', about: '' });
export const newContest = (kind = 'quiz'): ContestInput => ({
  name: '', about: '', rules: '', kind, startsAt: '', endsAt: '', questions: kind === 'draw' ? [] : [newQuestion()], scale: 5,
  winner: Object.keys(WINS[kind]!)[0]!, winners: kind === 'vote' || kind === 'rating' ? 1 : 3, tie: 'first', drawFrom: 0, rewards: [], results: 'after', reveal: 'each',
  consent: 'I agree to the rules and that my answers are kept to run this contest.', news: '', checkEmail: true, listed: true, tellWinners: true, maxEntries: 0,
  thanks: 'Thank you for taking part.',
});
/** A contest to start from, without what belongs to the one it was. */
export const inputOf = (c: ContestInput): ContestInput => Object.fromEntries(Object.keys(newContest()).map((k) => [k, c[k as keyof ContestInput]])) as ContestInput;
