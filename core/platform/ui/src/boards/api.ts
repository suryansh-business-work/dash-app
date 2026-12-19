import { localToday, orgApi, viewerTimeZone } from '../api.ts';
import type { Brand, Summary } from '../types.ts';

/** A dashboard as a screen shows it: `every` how many seconds it is good for, `at` when it was read. */
export type BoardAnswer = Summary & { id: string; name: string; every: number; at: string };
/** The same behind a link. `pass` opens it again without the password. */
export type SharedAnswer = BoardAnswer & { org: { name: string; brand: Brand | null }; expiresAt: string | null; pass: string | null };
/** A link to a dashboard; `url` only in the answer that made it. */
export type BoardLink = {
  id: string; label: string; locked: boolean; status: 'active' | 'used' | 'expired' | 'revoked'; uses: number;
  createdBy: string; createdAt: string; expiresAt: string | null; lastUsedAt: string | null; url?: string;
};

const day = () => ({ tz: viewerTimeZone(), today: localToday() });
const boardApi = (org: string, board: string) => `${orgApi(org)}/boards/${encodeURIComponent(board)}`;
export const boardPath = (org: string, board: string) => `${boardApi(org, board)}?${new URLSearchParams(day()).toString()}`;
export const boardLinksPath = (org: string, board: string) => `${boardApi(org, board)}/links`;
export const revokeLinkPath = (org: string, board: string, link: string) => `${boardLinksPath(org, board)}/${encodeURIComponent(link)}/revoke`;
export const sharedPath = (token: string) => `/api/shared/${encodeURIComponent(token)}`;
export const sharedAsk = (ask: { password?: string; pass?: string | null; again?: boolean }) => ({ ...day(), ...ask });
/** The page a TV shows: no menu, one screen, kept awake. */
export const tvPath = (org: string, board: string) => `/tv/${encodeURIComponent(org)}/${encodeURIComponent(board)}`;
