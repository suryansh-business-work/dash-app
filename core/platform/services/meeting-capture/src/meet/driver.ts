/**
 * What the session needs from a browser showing Google Meet. The session's decisions are made on these plain values
 * (meet/classify.ts), so they are tested without a browser; meet/chromium.ts is the one real implementation.
 */

/** What is on screen right now. */
export interface PageSnapshot {
  /** The page's visible text, shortened. */
  text: string;
  /** The in-call "Leave call" control: only there once admitted. */
  leaveButton: boolean;
  /** The pre-join "Your name" field. */
  nameInput: boolean;
  /** The pre-join "Ask to join" / "Join now" button. */
  joinButton: boolean;
  /** The people button's label and badge, when it is shown. */
  peopleLabel: string | null;
}

export interface MeetPage {
  /** True once the tab crashed, closed, or its browser went away. */
  readonly gone: boolean;
  /** Never throws: a part it cannot read is empty. */
  snapshot: () => Promise<PageSnapshot>;
  /** Closes the "use your microphone?" prompt and turns the microphone and camera off. */
  prepare: () => Promise<void>;
  /** Types the name and asks to join; false when there was no button to press. */
  askToJoin: (displayName: string) => Promise<boolean>;
  /** Posts a message in the call's chat; false when the chat could not be found. */
  sendChat: (message: string) => Promise<boolean>;
  /** Presses "Leave call" when it is there. */
  leave: () => Promise<void>;
}

export interface MeetBrowser {
  open: (url: string) => Promise<MeetPage>;
  close: () => Promise<void>;
}

/** Starts a browser whose sound plays into the given PulseAudio sink. */
export type LaunchMeetBrowser = (sink: string) => Promise<MeetBrowser>;
