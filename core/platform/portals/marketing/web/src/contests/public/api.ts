/** The public contest pages on the server (`/api/p/:org/contests…`): nobody is signed in, a person holds a token. */
import { request } from '@dashapp/platform-ui';
import type { Choice, Figure, Reward } from '../api.ts';

export type PublicPlace = { rank: number; shown: string; score: number; reward: string };
export type PublicResult = { title: string; version: number; at: string; rows: PublicPlace[] };
export type PublicContest = {
  id: string; name: string; about: string; rules: string; kind: string; state: string; startsAt: string | null; endsAt: string | null;
  questions: Array<{ id: string; text: string; options: Choice[]; points: number }> | null; asks: number; scale: number; winner: string; winners: number; rewards: Reward[];
  results: string; reveal: string; consent: string; news: string; checkEmail: boolean; thanks: string;
};
export type Given = { pick: string; stars: Record<string, number>; right?: boolean; points?: number; correct?: string; explain?: string };
export type View = {
  org: string; contest: PublicContest; entry: { shown: string; done: boolean; out: boolean; answers: Record<string, Given>; score: number | null; most: number } | null;
  figures: Figure[]; best: PublicPlace[]; place: { rank: number; of: number } | null; published: PublicResult | null;
};
export type PublicList = { org: string; items: PublicContest[]; boards: Array<{ id: string; name: string; about: string }> };
export type PublicBoard = {
  org: string; board: { id: string; name: string; about: string }; period: string; key: string; rows: PublicPlace[]; people: number; rewards: Reward[];
  earns: Array<{ name: string; points: number; per: number }>; published: PublicResult | null;
};

export const listPath = (org: string) => `/api/p/${org}/contests`;
export const viewPath = (org: string, id: string) => `${listPath(org)}/${encodeURIComponent(id)}`;
export const publicBoardPath = (org: string, board: string, period: string) => `/api/p/${org}/boards/${encodeURIComponent(board)}?period=${encodeURIComponent(period)}`;
const post = <T>(path: string, body: object) => request<T>(path, { method: 'POST', body });
/** The answer is a token, or that a code went out by email. */
export const enter = (org: string, id: string, body: object) => post<{ token?: string; code?: boolean }>(`${viewPath(org, id)}/enter`, body);
export const confirmCode = (org: string, id: string, email: string, code: string) => post<{ token: string }>(`${viewPath(org, id)}/confirm`, { email, code });
export const mine = (org: string, id: string, token: string) => post<View>(`${viewPath(org, id)}/me`, { token });
export const answer = (org: string, id: string, token: string, question: string, said: { pick: string; stars: Record<string, number> }) =>
  post<View>(`${viewPath(org, id)}/answer`, { token, question, ...said });

/** The token of a contest in this browser; without storage it lives as long as the page. */
const held = new Map<string, string>();
const keyOf = (org: string, id: string) => `dashapp.contest.${org}.${id}`;
export function tokenOf(org: string, id: string): string | null {
  const key = keyOf(org, id);
  try {
    return held.get(key) ?? localStorage.getItem(key);
  } catch {
    return null;
  }
}
export function keepToken(org: string, id: string, token: string | null): void {
  const key = keyOf(org, id);
  if (token) held.set(key, token);
  else held.delete(key);
  try {
    if (token) localStorage.setItem(key, token);
    else localStorage.removeItem(key);
  } catch {
    // The page keeps it.
  }
}
