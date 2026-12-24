/** The API of help tickets, policies and papers to sign, and tracked hours (`/api/o/:org/me/...`), and its shapes. */
import { request, type FileValue, type PortalRecord } from '@dashapp/platform-ui';
import { mePath } from './api.ts';

/** `handled`: the ones I answer, everyone's for the help desk (owners and admins). */
export type Tickets = { mine: PortalRecord[]; handled: PortalRecord[]; desk: boolean };
export type TicketMessage = {
  id: string;
  kind: 'reply' | 'note' | 'escalation' | 'status' | 'handler';
  name: string;
  /** What was said; the new status, or the new handler's name (empty for nobody). */
  text: string;
  files: FileValue[];
  at: string;
  mine: boolean;
};
export type TicketPage = { ticket: PortalRecord; files: FileValue[]; messages: TicketMessage[]; handles: boolean; asks: boolean };

export type Policy = {
  id: string; title: string; category: string | null; revision: number | null; effectiveDate: string | null;
  /** I have not accepted it, or not its present wording (`changed`). */
  waits: boolean; changed: boolean;
  /** What HR wrote with it, and until when they want it. */
  message: string | null; answerBy: string | null;
  acceptedAt: string | null; signedName: string | null;
};
export type PolicyText = Policy & { content: string; contentHash: string };
export type Paper = {
  id: string; title: string; kind: string; status: string; message: string | null; sentAt: string | null; answerBy: string | null; closedAt: string | null;
  /** Its wording is here, so it can be read and signed here; otherwise only with the link in Legal's email. */
  here: boolean;
  /** My answer while Legal has not confirmed it; `refused`: why Legal could not take it. */
  answer: { action: 'sign' | 'decline'; at: string; refused: string | null } | null;
};
export type PaperText = Paper & {
  number: string | null; facts: Array<[string, string]>; content: string; fingerprint: string;
  signatures: Array<{ name: string; designation: string; signedAt: string | null }>;
  signerName: string | null; designation: string | null;
};
export type Papers = { policies: Policy[]; papers: Paper[] };

export type Minutes = { workedMinutes: number; activeMinutes: number; offComputerMinutes: number; idleMinutes: number; targetMinutes: number };
/** `details`: my page in the Time Tracker, when I may open it. */
export type TrackedMonth = { month: string; today: string; total: Minutes; earned?: { rate: number; currency: string; amount: number } | null; days: Array<Minutes & { day: string }>; details: string | null };

const at = encodeURIComponent;
const post = <T = { ticket: PortalRecord }>(path: string, body: unknown) => request<T>(path, { method: 'POST', body });

export const ticketsPath = (org: string) => `${mePath(org)}/tickets`;
export const ticketPath = (org: string, id: string) => `${ticketsPath(org)}/${at(id)}`;
export const ticketFileUrl = (org: string, id: string, file: string) => `${ticketPath(org, id)}/files/${at(file)}`;
export const askForHelp = (org: string, body: { subject: string; category: string; priority: string; description: string; files: FileValue[] }) => post(ticketsPath(org), body);
export const replyTicket = (org: string, id: string, body: { text: string; files: FileValue[]; internal: boolean }) => post(`${ticketPath(org, id)}/replies`, body);
export const setTicketStatus = (org: string, id: string, status: string) => post(`${ticketPath(org, id)}/status`, { status });
export const giveTicket = (org: string, id: string, assignee: string) => post(`${ticketPath(org, id)}/handler`, { assignee });
export const escalateTicket = (org: string, id: string, reason: string) => post(`${ticketPath(org, id)}/escalate`, { reason });

export const policiesPath = (org: string) => `${mePath(org)}/policies`;
export const policyPath = (org: string, id: string) => `${policiesPath(org)}/${at(id)}`;
export const acceptPolicy = (org: string, id: string, body: { contentHash: string; signedName: string }) => post<PolicyText>(`${policyPath(org, id)}/accept`, body);

export const paperPath = (org: string, id: string) => `${mePath(org)}/papers/${at(id)}`;
export const signPaper = (org: string, id: string, body: { fingerprint: string; signedName: string; designation: string; initials: string; agree: boolean }) => post<PaperText>(`${paperPath(org, id)}/sign`, body);
export const declinePaper = (org: string, id: string, reason: string) => post<PaperText>(`${paperPath(org, id)}/decline`, { reason });

export const trackedPath = (org: string, month: string) => `${mePath(org)}/tracked?month=${at(month)}`;
