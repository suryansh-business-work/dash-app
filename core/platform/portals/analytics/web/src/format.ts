import { formatValue } from '@dashapp/platform-ui';
import type { Compare, Dimension, EventItem, FigureFormat, Tile } from './api.ts';

const oneDecimal = (value: number) => new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 }).format(value);

/** A duration in the largest unit that keeps it short: 850 ms, 12.4 sec, 38.5 min, 2.5 h. */
export function formatDuration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms)) return '—';
  if (ms >= 3_600_000) return `${oneDecimal(ms / 3_600_000)} h`;
  if (ms >= 60_000) return `${oneDecimal(ms / 60_000)} min`;
  if (ms >= 1000) return `${oneDecimal(ms / 1000)} sec`;
  return `${Math.round(ms)} ms`;
}

/** One figure as the dashboards write it. Percentages arrive as 0–100. */
export function formatFigure(value: number | null | undefined, format: FigureFormat): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return '—';
  switch (format) {
    case 'currency':
      return formatValue(value, 'currency');
    case 'percent':
      return `${oneDecimal(value)}%`;
    case 'duration':
      return formatDuration(value);
    case 'seconds':
      return `${oneDecimal(value)} sec`;
    case 'days':
      return `${oneDecimal(value)} days`;
    default:
      return formatValue(value, 'number');
  }
}

/** The change of a tile against the period before, in %; null when there is nothing to compare with. */
export function changeOf(tile: Pick<Tile, 'value' | 'previous'>): number | null {
  if (tile.value === null || tile.previous === null || tile.previous === 0) return null;
  return ((tile.value - tile.previous) / Math.abs(tile.previous)) * 100;
}

/** "+12.5% vs the period before", and whether that is good news. */
export function changeLine(tile: Pick<Tile, 'value' | 'previous' | 'higherIsBetter'>, compare: Compare = 'previous'): { text: string; tone: 'good' | 'bad' | 'neutral' } {
  const before = compare === 'year' ? 'the same time last year' : 'the period before';
  const change = changeOf(tile);
  if (tile.value === null) return { text: 'No data yet', tone: 'neutral' };
  if (change === null) return { text: 'No earlier figure to compare', tone: 'neutral' };
  if (change === 0) return { text: `Same as ${before}`, tone: 'neutral' };
  const better = change > 0 === tile.higherIsBetter;
  return { text: `${change > 0 ? '+' : ''}${oneDecimal(change)}% vs ${before}`, tone: better ? 'good' : 'bad' };
}

/** "2026-12-01T10:00:00Z" as the viewer's date and time. */
export function when(iso: string | null | undefined): string {
  if (!iso) return '—';
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' }).format(date);
}

/** "1 Dec 2026 – 14 Dec 2026": the days of a period whose end is the start of the day after. */
export function daysOf({ from, to }: Readonly<{ from: string; to: string }>): string {
  const day = (at: number) => new Intl.DateTimeFormat(undefined, { dateStyle: 'medium' }).format(new Date(at));
  return `${day(Date.parse(from))} – ${day(Date.parse(to) - 1)}`;
}

const CHANNELS: Record<string, string> = { direct: 'Direct', search: 'Organic search', social: 'Social', email: 'Email', paid: 'Paid ads', messages: 'Messages', ai: 'AI assistants', referral: 'Other websites', campaign: 'Other campaigns' };

const named = (type: 'region' | 'language', code: string) => new Intl.DisplayNames(undefined, { type }).of(code)!;

/** A value of a visitor grouping in words; visits that never told are "Not known". */
export function originLabel(dimension: Dimension, key: string): string {
  if (key === '' || key === '(none)') return 'Not known';
  if (dimension === 'channel') return CHANNELS[key] ?? key;
  if (dimension === 'country') return named('region', key);
  if (dimension === 'language') return named('language', key);
  if (dimension === 'device') return key[0]!.toUpperCase() + key.slice(1);
  return key;
}

/** The kinds of events a list can be narrowed to, as the server knows them. */
export const KINDS = [
  ['', 'Everything'],
  ['screens', 'Screens'],
  ['clicks', 'Clicks'],
  ['errors', 'Errors'],
  ['frustration', 'Frustration'],
] as const;

/** What one event says, in words. */
export function describeEvent(e: EventItem): string {
  if (e.name === 'screen_view') return `Opened ${e.screenName || 'a screen'}${e.previousScreen ? ` from ${e.previousScreen}` : ''}`;
  if (e.name === 'element_click') return `Clicked ${e.elementName || e.elementId || 'an element'}${e.screenName ? ` on ${e.screenName}` : ''}`;
  return e.name.replaceAll('_', ' ');
}

/** A person as the pages name them: their id, or "Visitor" and the device for someone never signed in. */
export function personLabel(actor: string): string {
  return actor.startsWith('d:') ? `Visitor ${actor.slice(2, 10)}` : actor;
}

/** "2026-11" as "November 2026". */
export const monthName = (month: string): string => new Intl.DateTimeFormat(undefined, { month: 'long', year: 'numeric', timeZone: 'UTC' }).format(new Date(`${month}-01T00:00:00Z`));

/** The month it is here, as `YYYY-MM`. */
export function thisMonth(now = new Date()): string {
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}`;
}

/** A figure of the growth planner. Percentages arrive as 0–100; money without a currency is a plain figure. */
export function formatUnit(value: number | null | undefined, unit: 'number' | 'money' | 'percent', currency: string): string {
  if (unit === 'percent') return formatFigure(value, 'percent');
  return formatValue(value, unit === 'money' && currency ? 'currency' : 'number', currency);
}
