/** What accounts are made of, without Zod, so the web pages can use it too. */

/** How a person proves the second step: their app, a code sent to them, or one of their recovery codes. */
export const METHODS = ['app', 'message', 'recovery'] as const;
export type Method = (typeof METHODS)[number];

/** Where sign-in codes can be sent. */
export const CHANNELS = ['email', 'sms'] as const;
export type Channel = (typeof CHANNELS)[number];
export const CHANNEL_NAMES: Record<Channel, string> = { email: 'Email', sms: 'Text message' };

/** What an organization asks of its people: nothing, any second step, or an authenticator app. */
export const RULES = ['off', 'any', 'app'] as const;
export type Rule = (typeof RULES)[number];

export const CODE_MINUTES = 10;
export const CHALLENGE_MINUTES = 10;
export const RECOVERY_CODES = 10;

/** How long an emailed "choose a new password" link works. */
export const RESET_MINUTES = 30;

/** The longest an account waits before it is deleted. */
export const MAX_DELETION_DAYS = 90;
