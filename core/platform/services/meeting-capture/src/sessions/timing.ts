/** Every wait the session makes. Tests pass their own; production uses TIMING. */
export interface Timing {
  /** Between two looks at the page while joining. */
  joinPollMs: number;
  /** Between two looks at the page in the call. */
  meetingPollMs: number;
  /** Before asking to join, how long the page may take to show its join screen. */
  joinScreenMs: number;
  /** Between two presses of "Ask to join" while still on the join screen. */
  askRetryMs: number;
  /** Presses of "Ask to join" before giving up. */
  maxAsks: number;
  launchMs: number;
  /** Any single step on the page: leaving, posting the consent message. */
  stepMs: number;
  /** How long the call may look like anything but the call before the worker rejoins. */
  lostGraceMs: number;
  rejoinAttempts: number;
}

export const TIMING: Timing = {
  joinPollMs: 1_000,
  meetingPollMs: 5_000,
  joinScreenMs: 60_000,
  askRetryMs: 15_000,
  maxAsks: 4,
  launchMs: 90_000,
  stepMs: 15_000,
  lostGraceMs: 30_000,
  rejoinAttempts: 2,
};
