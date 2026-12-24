/** The forms' rules: the same as the server's, which checks everything again (scopes and events against its own lists). */
import { rules, y } from '@dashapp/platform-ui';
import type { RecordAccess } from './api.ts';

export const MAX_NAME_LENGTH = 80;
export const MAX_PER_MINUTE = 6000;

const name = (what: string) => y.string().trim().required(`${what} is required`).max(MAX_NAME_LENGTH, `${what} must be ${MAX_NAME_LENGTH} characters or less`);
const scopes = y.array(y.string().defined()).defined();
const notes = rules.text(10_000);
const records = y.mixed<RecordAccess>().defined();
/** A day from today on, or nothing. */
const lastDay = (today: string) => rules.textOrNull().test('from-today', 'Pick today or a later day.', (day) => !day || day >= today);

export const keySchema = (today: string) => y.object({ name: name('Key name'), client: rules.textOrNull(), scopes, expiresOn: lastDay(today), notes, records });

export const accessSchema = y.object({ records });

export const clientSchema = (today: string) =>
  y.object({
    name: name('Client name'),
    owner: rules.text(200),
    contactEmail: rules.email(),
    environment: y.string().oneOf(['sandbox', 'production'] as const).required(),
    scopes,
    rateLimit: rules.whole(1, MAX_PER_MINUTE, `Use a whole number from 1 to ${MAX_PER_MINUTE}.`),
    notes,
    expiresOn: lastDay(today),
  });

const isHttps = (v: string) => URL.canParse(v) && new URL(v).protocol === 'https:';

export const webhookSchema = y.object({
  name: name('Webhook name'),
  url: y.string().trim().required('The address is required').test('https', 'Use a full https address, such as https://api.example.com/hooks.', (v) => !v || isHttps(v)),
  events: y.array(y.string().defined()).defined().min(1, 'Choose at least one event.').max(30, 'Choose at most 30 events, or all events of a module.'),
});
