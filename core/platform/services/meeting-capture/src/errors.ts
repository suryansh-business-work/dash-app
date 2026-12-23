/**
 * A failure the portal is allowed to see: a stable code and a sentence with no page content, no address and no secret
 * in it. Anything else that throws inside the worker is answered as INTERNAL and only logged here.
 */
export interface FieldError {
  path: string;
  message: string;
}

export class WorkerError extends Error {
  readonly code: string;
  readonly status: number;
  readonly fields: readonly FieldError[];

  constructor(code: string, message: string, status = 400, fields: readonly FieldError[] = []) {
    super(message);
    this.name = 'WorkerError';
    this.code = code;
    this.status = status;
    this.fields = fields;
  }
}

export const notFound = (what: string): WorkerError => new WorkerError('NOT_FOUND', `${what} not found`, 404);
export const conflict = (code: string, message: string): WorkerError => new WorkerError(code, message, 409);

/** Why a session ended without doing its job. */
export type FailureCode =
  | 'INVALID_LINK'
  | 'SIGN_IN_REQUIRED'
  | 'DENIED'
  | 'REMOVED'
  | 'ADMISSION_TIMEOUT'
  | 'MEETING_ENDED'
  | 'VERIFICATION_REQUIRED'
  | 'BROWSER_CRASHED'
  | 'CAPTURE_FAILED'
  | 'DISK_FULL'
  | 'INTERNAL';

/** Plain sentences a person can read in the portal. */
export const FAILURE_MESSAGES: Readonly<Record<FailureCode, string>> = {
  INVALID_LINK: 'The meeting link is not a valid Google Meet code',
  SIGN_IN_REQUIRED: 'This meeting does not let guests join without a Google account',
  DENIED: 'The host did not let the note taker into the call',
  REMOVED: 'The note taker was removed from the call',
  ADMISSION_TIMEOUT: 'Nobody let the note taker into the call in time',
  MEETING_ENDED: 'The meeting ended before the note taker was let in',
  VERIFICATION_REQUIRED: 'Google asked for a human verification, which the note taker never attempts',
  BROWSER_CRASHED: 'The browser stopped and could not rejoin the call',
  CAPTURE_FAILED: 'The audio recording stopped unexpectedly',
  DISK_FULL: 'The worker ran out of room to record',
  INTERNAL: 'The note taker failed unexpectedly',
};

/** A session's failure, with the code the portal keys on. */
export class MeetFailure extends Error {
  readonly code: FailureCode;

  constructor(code: FailureCode, message: string = FAILURE_MESSAGES[code]) {
    super(message);
    this.name = 'MeetFailure';
    this.code = code;
  }
}
