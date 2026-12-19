/**
 * What the pages for people outside the organization ask the server. An applicant has no account: what they may see
 * hangs on the key their emailed code gave them, sent as a header and kept for this browser tab only.
 */
import { ApiError, t } from '@dashapp/platform-ui';

export type Choice = { value: string; label: string };
export type Question = { key: string; label: string; type: string; required: boolean; options: string[]; help: string };
export type SentFile = { id: string; name: string; mime: string; size: number };
export type Line = { from: string; by: string; text: string; at: string };
export type Case = {
  id: string; version: number; createdAt: string; updatedAt: string; number: string; kind: string; title: string; status: string; about: string;
  name: string; company: string; thread: Line[]; answers: Array<{ label: string; value: string }> | null; files: SentFile[];
};
export type ApplyPage = {
  org: string; logo: string | null; open: boolean; word: string; title: string; maxMb: number; maxFiles: number;
  intro?: string; consent?: string; kinds?: Choice[]; questions?: Question[]; filesHint?: string;
};
/** An application kept for later, with the files that are still there. */
export type Draft = { kind: string; name: string; company: string; phone: string; answers: Record<string, string>; files: SentFile[]; savedAt: string };
export type Mine = { email: string; case: Case | null; blocked: string | null; signIn: boolean; draft: Draft | null; draftDays: number };

export type Seat = { org: string; orgName: string; partner: string; name: string };
export type Paper = { key: string; label: string; required: boolean; status: string; case: string };
export type Home = {
  org: string; logo: string | null; name: string; email: string; word: string; kinds: string[]; services: Choice[]; papers: Paper[];
  maxMb: number; maxFiles: number; open: number; waiting: number; money: Sums; trend: Trend; recent: Case[];
};
export type Sums = { currency: string; paid: number; coming: number; waiting: number };
/** A month (its first day) with what was earned and paid out in it. */
export type Trend = { months: string[]; earned: number[]; paid: number[] };
type Part = number | null;
export type Payment = { kind: string; about: string; amount: number; state: string; day: string; reference: string; gross: Part; commission: Part; tax: Part };
export type PayAccount = { id: string; label: string; last4: string; verified: boolean };
export type OwnWallet = { available: number; currency: string; minimum: number; accounts: PayAccount[] };
export type Withdrawal = { id: string; asked: number; amount: number; status: string; reason: string; note: string; label: string; last4: string; at: string };
export type Wallet = Sums & { items: Payment[]; wallet: OwnWallet | null; requests: Withdrawal[] };
export type Text = { title: string; text: string; topic: string; since: string };
export type Reading = { policies: Text[]; faqs: Text[] };

/** Pieces of a file: the server takes no larger body. */
export const PIECE = 200 * 1024;

type Ask = { method?: string; key?: string | null; body?: unknown; raw?: Blob };

/** A JSON request with the applicant's key, or with a piece of a file as it is. */
export async function call<T>(path: string, { method = 'GET', key, body, raw }: Ask = {}): Promise<T> {
  const headers: Record<string, string> = { accept: 'application/json' };
  if (method !== 'GET') headers['x-portal-request'] = '1';
  if (key) headers['x-apply-key'] = key;
  headers['content-type'] = raw ? 'application/octet-stream' : 'application/json';
  const answer = await fetch(path, { method, headers, credentials: 'same-origin', body: raw ?? (body === undefined ? undefined : JSON.stringify(body)) });
  const data = (await answer.json().catch(() => null)) as (T & { error?: string; fields?: Record<string, string> }) | null;
  if (!answer.ok) throw new ApiError(answer.status, t(data?.error ?? 'Something went wrong. Please try again.'), data?.fields, data);
  return data as T;
}

/** Sends a file piece by piece to `path`, and answers with what a request keeps of it. */
export async function sendFile(path: string, file: File, key?: string | null): Promise<SentFile> {
  let at = 0;
  let upload = '';
  for (;;) {
    const where: Record<string, string> = upload ? { upload, at: String(at) } : { name: file.name, size: String(file.size) };
    const raw = file.slice(at, at + PIECE);
    const got = await call<{ upload: string; next: number } | SentFile>(`${path}?${new URLSearchParams(where)}`, { method: 'POST', key, raw });
    if ('id' in got) return got;
    ({ upload, next: at } = got);
  }
}

const slot = (org: string) => `partner-key:${org}`;
export const readKey = (org: string) => sessionStorage.getItem(slot(org));
export const keepKey = (org: string, key: string | null) => (key ? sessionStorage.setItem(slot(org), key) : sessionStorage.removeItem(slot(org)));
