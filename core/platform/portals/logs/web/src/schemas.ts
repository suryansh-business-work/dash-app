/** What the forms check before they send: the server's own limits. */
import { rules, y } from '@dashapp/platform-ui';

const { text } = rules;
const flag = y.boolean().default(false);

/** Why an error is resolved, ignored or open again. */
export const noteSchema = y.object({ note: text(500) });
export const bugSchema = y.object({ title: text(180), severity: text(), description: text(2000) });

/** A key; `sites` is typed as one address on each line. */
export const keySchema = y.object({
  name: text(80).required('Say what uses it.'),
  may: text(),
  sites: y.array(y.string().defined()).transform((_, typed) => String(typed).split(/\s+/).filter(Boolean)).max(20, 'Name at most 20 websites.').default([]),
});

const days = () => rules.whole(0, 3650, 'Use 1 to 3650 days, or 0 to keep them for ever.');
const target = (most: number, message: string) => y.number().typeError(message).min(0, message).max(most, message).nullable().default(null);
const many = () => target(1e9, 'Use 0 or more.');
const share = () => target(100, 'Use 0 to 100 percent.');

export const settingsSchema = y.object({
  on: y.object({ error: flag, warn: flag, info: flag, debug: flag }),
  levels: y.object({ error: days(), warn: days(), info: days(), debug: days() }),
  messageDays: days(),
  messagePrices: y.array(y.object({
    channel: text(),
    countryCode: text().matches(/^\d{0,6}$/, 'Only the digits of the calling code, like 44.')
      .when('channel', { is: 'email', then: (code) => code.max(0, 'An email has no country. Leave it empty.') }),
    category: text().when('channel', { is: (channel: string) => channel !== 'whatsapp', then: (kind) => kind.transform(() => '') }),
    price: y.number().typeError('Use 0 to 10000.').required('Use 0 to 10000.').min(0, 'Use 0 to 10000.').max(10_000, 'Use 0 to 10000.'),
  })).default([]),
  targets: y.object({ errorsPerDay: many(), deliveryRate: share(), paymentSuccess: share(), blockedPerDay: many() }),
});
