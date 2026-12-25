/**
 * Sends codes and notices about an account. Email goes through the super-admin's mail relay; text messages through the
 * Twilio account under Integrations, when that is the SMS provider in use. A code is in the message and nowhere else:
 * not in a log, an event, an answer or the database.
 */
import type { UserDoc } from '../auth.ts';
import { fetchService, text as textOf } from '../clients/http.ts';
import { inUse, resolve } from '../integrations.ts';
import { sender } from '../mailer.ts';
import { escapeHtml, mailFrame, renderMail } from '../platform/mailFrame.ts';
import { HttpError } from '../validate.ts';
import { CODE_MINUTES, type Channel } from './schemas.ts';

const HOUR = 60 * 60_000;
/** Codes to one address or number per hour, whoever asks for them. */
const MAX_PER_TARGET = 6;
const sentTo = new Map<string, number[]>();

function assertMaySend(target: string, now = Date.now()): void {
  if (sentTo.size > 10_000) sentTo.clear();
  const recent = (sentTo.get(target) ?? []).filter((at) => now - at < HOUR);
  if (recent.length >= MAX_PER_TARGET) throw new HttpError(429, 'Too many codes were sent. Try again in an hour.');
  sentTo.set(target, [...recent, now]);
}

const twilio = async () => ((await inUse('sms')) === 'twilio-sms' ? resolve('twilio-sms', 'production') : null);

/** Which channels this server can use at all. */
export async function channelsReady(): Promise<Record<Channel, boolean>> {
  return { email: sender() !== null, sms: (await twilio()) !== null };
}

/** The person's own address on a channel, or null. */
export const addressOn = (user: UserDoc, channel: Channel): string | null => (channel === 'email' ? user.email : user.phone ?? null);

/** a••••@acme.com or ••••••3210: enough to know which one, not enough to learn it. */
export function masked(address: string): string {
  const at = address.lastIndexOf('@');
  return at > 0 ? `${address.slice(0, 1)}••••${address.slice(at)}` : `••••••${address.slice(-4)}`;
}

type Notice = { name: string; subject: string; lines: string[]; button?: { label: string; url: string } };

/** An email in the frame every super-admin email has. Lines are plain text. */
export async function sendNotice(to: string, { name, subject, lines, button }: Notice): Promise<void> {
  const send = sender();
  if (!send) return;
  const mail = await renderMail(
    subject,
    mailFrame({
      title: subject, preview: lines[0] ?? subject, heading: `Hi ${escapeHtml(name)},`, body: lines.map((line) => `<mj-text>${escapeHtml(line)}</mj-text>`).join(''),
      ...(button ? { button } : {}), footer: 'You get this email because it is about your DashApp account.',
    }),
    [`Hi ${name},`, '', ...lines, ...(button ? ['', `${button.label}: ${button.url}`] : []), '', '— DashApp'],
  );
  await send({ to, ...mail });
}

/** For notices that must not hold up, or undo, what they tell about. */
export function noticeSoon(to: string, notice: Notice): void {
  sendNotice(to, notice).catch((error: unknown) => console.error('Could not send an account email:', error instanceof Error ? error.message : 'unknown error'));
}

async function sendSms(to: string, body: string): Promise<void> {
  const config = await twilio();
  if (!config) throw new HttpError(503, 'This server cannot send text messages');
  const { accountSid = '', authToken = '', from = '' } = config;
  const response = await fetchService('The text message service', `${process.env.PORTAL_TWILIO_API ?? 'https://api.twilio.com'}/2010-04-01/Accounts/${encodeURIComponent(accountSid)}/Messages.json`, {
    method: 'POST',
    headers: { authorization: `Basic ${Buffer.from(`${accountSid}:${authToken}`).toString('base64')}`, 'content-type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({ To: to, Body: body, [from.startsWith('MG') ? 'MessagingServiceSid' : 'From']: from }),
  });
  if (response.ok) return;
  const answer = (await response.json().catch(() => ({}))) as { code?: unknown };
  // The provider's own text can repeat the message, so only its number is kept.
  console.error(`Twilio refused a code (${response.status}, ${textOf(answer.code) || 'no code'})`);
  throw new HttpError(502, 'The text message could not be sent. Try again, or use another way.');
}

/** A notice in the place of a code, counted and failing like one, so nobody can tell from the answer which was sent. */
export async function sendInstead(to: string, notice: Notice): Promise<void> {
  assertMaySend(to);
  if (!sender()) throw new HttpError(503, NO_MAIL);
  await sendNotice(to, notice).catch(() => { throw new HttpError(502, NOT_SENT); });
}

const NO_MAIL = 'This server cannot send email';
const NOT_SENT = 'The email could not be sent. Try again in a few minutes.';
const NOT_ME = 'If you did not ask for it, someone may know your password. Change it under Profile.';

/** Sends a code. `what` finishes "Your code to …"; `notMe` tells, in an email, what to do about a code nobody asked for. */
export async function sendCode(channel: Channel, to: string, name: string, code: string, what: string, notMe = NOT_ME): Promise<void> {
  assertMaySend(to);
  if (channel === 'sms') {
    await sendSms(to, `${code} is your DashApp code to ${what}. It works for ${CODE_MINUTES} minutes. Do not share it with anyone.`);
    return;
  }
  if (!sender()) throw new HttpError(503, NO_MAIL);
  try {
    // The code is not in the subject: phones show subjects on the lock screen.
    await sendNotice(to, {
      name, subject: 'Your DashApp code',
      lines: [`Your code to ${what} is: ${code}`, `It works once, for ${CODE_MINUTES} minutes. Nobody from DashApp will ever ask you for it.`, notMe],
    });
  } catch {
    throw new HttpError(502, NOT_SENT);
  }
}
