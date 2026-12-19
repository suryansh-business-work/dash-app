/** Accounts belong to Admin: what HR may ask for, what came back, and the words for it. */
import { notifyError, notifySuccess, type FormOption, type Tone } from '@dashapp/platform-ui';

export type AccessAsk = {
  id: string; action: string; role: string; portals: string[]; note: string; status: string; by: string; at: string; answer: string; answeredBy: string; answeredAt: string;
  /** The day it should happen, and what became of it once Admin approved it. */
  due: string; accessStatus: string; accessAnswer: string; accessAt: string;
};
export type Access = { member: { email: string; role: string; portals: string[] } | null; /** No member now, but Admin can allow them in again. */ blocked: boolean; requests: AccessAsk[]; portals: FormOption[]; admin: string };
/** What the hire form offers: every portal, the ones their department usually has, and members without an employee record. */
export type AccessChoices = { portals: FormOption[]; usual: string[]; members: Array<{ email: string; role: string; portals: string[] }> };

/** A hire, an exit or a rehire that asked Admin for something next to it. */
export type AccessAnswer = { access?: { asked: boolean; why?: string } | null };

/** Says whether Admin was asked; the change itself is saved either way. */
export function tellAccess(answer: AccessAnswer | null) {
  if (answer?.access?.asked) notifySuccess('Admin was asked about their account.');
  else if (answer?.access) notifyError(`Saved, but Admin was not asked about their account: ${answer.access.why}`);
}

export const ACCOUNT_ROLE: Record<string, string> = { member: 'Member', admin: 'Admin of the organization', owner: 'Owner' };
export const ACTION: Record<string, string> = {
  invite: 'Create an account', access: 'Change the portals', suspend: 'Block sign-in', restore: 'Allow sign-in again', remove: 'Remove the account',
};
const ASK_STATUS: Record<string, string> = { asked: 'Waiting for Admin', approved: 'Approved', declined: 'Declined', closed: 'Taken back' };
const ASK_TONE: Record<string, Tone> = { asked: 'warn', approved: 'good', declined: 'bad', closed: 'neutral' };
const BECAME: Record<string, [string, Tone]> = {
  planned: ['Approved, not due yet', 'info'], asked: ['Being done', 'info'], done: ['Done', 'good'], refused: ['Could not be done', 'bad'], cancelled: ['Not done', 'neutral'],
};
/** Where a request stands: what came of the change itself, else the answer of Admin. */
export function standing(r: AccessAsk): [string, Tone] {
  const came = r.status === 'closed' && r.accessStatus !== 'done' ? undefined : BECAME[r.accessStatus];
  return came ?? [ASK_STATUS[r.status]!, ASK_TONE[r.status]!];
}
/** Admin has not answered, or waits for the day. */
export const canTakeBack = (r: AccessAsk) => r.status === 'asked' || (r.status === 'approved' && r.accessStatus === 'planned');
/** Asking for these says which portals and which role. */
export const withPortals = (action: string) => action === 'invite' || action === 'access';
