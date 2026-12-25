/** What the table-service pages share: the checks of the menu's sizes, extras and hours, as the server makes them. */
import type { Tone } from '@dashapp/platform-ui';

/** What is wrong with lines like `Large | 40` (a name, then the price it adds), or null. Mirrors `menu::choices`. */
export function choicesProblem(raw: string): string | null {
  const seen = new Set<string>();
  for (const line of raw.split('\n').map((l) => l.trim()).filter(Boolean)) {
    const cut = line.indexOf('|');
    const name = (cut < 0 ? line : line.slice(0, cut)).trim();
    const price = cut < 0 ? '0' : line.slice(cut + 1).trim();
    if (!/^-?\d+(\.\d+)?$/.test(price)) return `“${line}”: write name | price added, like Large | 40.`;
    if (!name || name.length > 60) return `“${line}”: give it a name of at most 60 characters.`;
    if (seen.has(name.toLowerCase())) return `“${name}” is there twice.`;
    seen.add(name.toLowerCase());
  }
  return null;
}

/** What an item is made of, as a guest reads it, and the colour of its mark. */
export const DIETS: Readonly<Record<string, { label: string; tone: 'success.main' | 'warning.main' | 'error.main' }>> = {
  veg: { label: 'Vegetarian', tone: 'success.main' }, vegan: { label: 'Vegan', tone: 'success.main' }, egg: { label: 'With egg', tone: 'warning.main' }, meat: { label: 'Non-vegetarian', tone: 'error.main' },
};

/** A time of day like 07:30, or nothing. */
export const CLOCK = /^(([01]?\d|2[0-3]):[0-5]\d)?$/;

/** How long ago, in minutes, for a kitchen timer. */
export const since = (minutes: number): string => (minutes < 1 ? 'just now' : `${minutes} min`);

const TONES: Readonly<Record<string, Tone>> = {
  placed: 'warn', open: 'neutral', preparing: 'info', ready: 'good', served: 'neutral', billed: 'good', cancelled: 'bad',
  free: 'good', busy: 'warn', reserved: 'info', cleaning: 'neutral', new: 'warn', done: 'neutral',
};

/** The tone of an order's, a table's or a ticket's status. */
export const tone = (status: string): Tone | undefined => TONES[status];
