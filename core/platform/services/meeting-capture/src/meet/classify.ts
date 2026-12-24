import type { FailureCode } from '../errors.js';
import type { PageSnapshot } from './driver.js';

/**
 * Where a Google Meet tab is, from what it shows. Pure: every decision the session takes about the page is made here,
 * on text and landmarks only.
 */
export type PageState =
  | { kind: 'IN_MEETING'; participants: number | null }
  | { kind: 'WAITING' }
  | { kind: 'PRE_JOIN' }
  | { kind: 'LOADING' }
  | { kind: 'ENDED'; removed: boolean }
  | { kind: 'FAILED'; code: FailureCode };

/** Meet writes both ' and ’. */
const Q = "['’]";

/** Checked in this order; the first that matches wins. */
const FAILURES: ReadonlyArray<{ code: FailureCode; patterns: readonly RegExp[] }> = [
  {
    // Never answered, never worked around: the session ends.
    code: 'VERIFICATION_REQUIRED',
    patterns: [/unusual traffic/i, new RegExp(`verify (that )?you${Q}?re (a )?human`, 'i'), /not a robot/i, /captcha/i],
  },
  { code: 'INVALID_LINK', patterns: [/check your meeting code/i, /invalid video call name/i, /meeting code (is )?(invalid|not valid)/i] },
  { code: 'SIGN_IN_REQUIRED', patterns: [new RegExp(`you can${Q}?t join this video call`, 'i'), /sign in to join/i] },
  { code: 'DENIED', patterns: [/denied your request/i, new RegExp(`you can${Q}?t join this call`, 'i'), /request to join was (denied|declined)/i] },
];

const REMOVED: readonly RegExp[] = [new RegExp(`you${Q}?ve been removed`, 'i'), /you were removed/i, /removed you from the (meeting|call)/i];

const ENDED: readonly RegExp[] = [/\bcall (has )?ended/i, /meeting has ended/i, /you left the meeting/i, /return to home screen/i];

const WAITING: readonly RegExp[] = [
  /asking to be let in/i,
  new RegExp(`you${Q}?ll join the call when someone lets you in`, 'i'),
  /waiting for (the host|someone) to let you in/i,
];

const matches = (text: string, patterns: readonly RegExp[]): boolean => patterns.some((pattern) => pattern.test(text));

/** The people button counts everyone, the note taker too; unknown is null. */
export function participantsFrom(label: string | null): number | null {
  const found = /\d+/.exec(label ?? '');
  return found ? Math.max(0, Number(found[0]) - 1) : null;
}

export function classifyPage(snapshot: PageSnapshot): PageState {
  // In the call, the text includes the chat, which anyone can type anything into: only landmarks count.
  if (snapshot.leaveButton) return { kind: 'IN_MEETING', participants: participantsFrom(snapshot.peopleLabel) };
  const failure = FAILURES.find((rule) => matches(snapshot.text, rule.patterns));
  if (failure) return { kind: 'FAILED', code: failure.code };
  if (matches(snapshot.text, REMOVED)) return { kind: 'ENDED', removed: true };
  if (matches(snapshot.text, ENDED)) return { kind: 'ENDED', removed: false };
  if (matches(snapshot.text, WAITING)) return { kind: 'WAITING' };
  if (snapshot.nameInput || snapshot.joinButton) return { kind: 'PRE_JOIN' };
  return { kind: 'LOADING' };
}
