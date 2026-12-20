/** Points and leaderboards on the server (`/api/o/:org/points…`) and the shapes it answers with. */
import { orgApi, request } from '@dashapp/platform-ui';
import type { Place, Published, Reward } from '../contests/api.ts';

export type Board = { id: string; name: string; about: string; public: boolean; top: number };
export type Rule = { name: string; source: string; board: string; points: number; per: number; most: number; perDay: number; on: boolean };
export type Prize = Reward & { board: string; period: string; on: boolean };
export type Plan = { boards: Board[]; rules: Rule[]; rewards: Prize[]; lowest: number };
export type Line = {
  id: string; board: string; person: string; name: string; source: string; rule: string; label: string; points: number; at: string; counts: string; by: string; note: string; undo: boolean;
};
export type Standing = {
  board: Board; period: string; key: string; from: string | null; until: string | null; over: boolean; rows: Place[]; people: number; rewards: Reward[]; versions: Published[];
};
export type Person = { person: string; name: string; boards: Array<{ board: string; balance: number }>; lines: Line[] };

export const SOURCES: Record<string, string> = {
  orders: 'An order is paid', reviews: 'A review is published', bookings: 'A booking is completed', payments: 'A payment arrives', leads: 'A lead becomes a customer',
  'contest-entry': 'Somebody takes part in a contest', 'contest-win': 'Somebody wins a contest',
};
/** What comes with an amount of money. */
export const MONEY = ['orders', 'payments', 'bookings'];
export const PERIODS: Record<string, string> = { month: 'Each month', year: 'Each year' };

export const planPath = (org: string) => `${orgApi(org)}/points/plan`;
export const boardPath = (org: string, board: string, period: string) => `${orgApi(org)}/points/boards/${encodeURIComponent(board)}?period=${encodeURIComponent(period)}`;
export const personPath = (org: string, email: string) => `${orgApi(org)}/points/person?email=${encodeURIComponent(email)}`;
export const savePlan = (org: string, body: Plan) => request<Plan>(planPath(org), { method: 'PUT', body });
export const readHistory = (org: string, query: Record<string, string>, signal: AbortSignal) =>
  request<{ items: Line[]; total: number }>(`${orgApi(org)}/points/history?${new URLSearchParams(query).toString()}`, { signal });
/** `once` in the body is the form's own id, so that sending it twice counts once. */
export const givePoints = (org: string, body: object) => request<{ balance: number }>(`${orgApi(org)}/points/give`, { method: 'POST', body });
