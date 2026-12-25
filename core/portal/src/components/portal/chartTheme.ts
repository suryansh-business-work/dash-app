import type { ChartSpec, ValueFormat } from '../../../server/portals/types.ts';
import { formatDay } from '../../dates.tsx';
import type { ThemeMode } from '../../theme.ts';

/**
 * Categorical slots in fixed order (dataviz reference palette), validated against the portal's surfaces: dark #151517
 * passes every check; light passes with sub-3:1 contrast on four hues, relieved by legends and the table view.
 * A series keeps its slot by entity (portal or option order), never by rank.
 */
const SERIES: Record<ThemeMode, string[]> = {
  light: ['#257de0', '#f47230', '#00b894', '#f2a600', '#ee7fac', '#008a17', '#6a4ce2', '#ec4647'],
  dark: ['#338ced', '#e76624', '#00a888', '#d28e05', '#e24d8b', '#0aac23', '#9887ef', '#eb6263'],
};
/** Reserved status colours; always shown with a label (legend or chip), never colour alone. */
const STATUS: Record<string, string> = { healthy: '#0aac23', warning: '#fbb315', failing: '#dc3c3d' };
const NEUTRAL: Record<ThemeMode, string> = { light: '#c2c2c2', dark: '#5a5a60' };

export function seriesColor(mode: ThemeMode, index: number): string {
  return SERIES[mode][index % SERIES[mode].length] ?? '#888888';
}

export function statusColor(mode: ThemeMode, key: string): string {
  return STATUS[key] ?? NEUTRAL[mode];
}

export function formatValue(value: number | null, format: ValueFormat, currency = 'INR', compact = false): string {
  if (value === null) return '—';
  if (format === 'percent') return new Intl.NumberFormat(undefined, { style: 'percent', maximumFractionDigits: 0 }).format(value);
  const options: Intl.NumberFormatOptions = format === 'currency' ? { style: 'currency', currency, maximumFractionDigits: 0 } : { maximumFractionDigits: 2 };
  if (compact && Math.abs(value) >= 10_000) Object.assign(options, { notation: 'compact', maximumFractionDigits: 1 });
  return new Intl.NumberFormat(undefined, options).format(value);
}

export function axisLabel(spec: ChartSpec, label: string): string {
  return spec.axis === 'date' ? formatDay(label) : label;
}

const sum = (values: number[]) => values.reduce((total, value) => total + value, 0);

/** One-sentence takeaway, shown under the title and used as the chart's accessible description. */
export function summarize(spec: ChartSpec): string {
  const totals = spec.labels.map((_, i) => sum(spec.series.map((series) => series.data[i] ?? 0)));
  const total = sum(totals);
  const fmt = (value: number) => formatValue(value, spec.format, spec.currency);
  if (total === 0) return 'No data yet.';
  if (spec.status) {
    const count = (key: string) => sum(spec.series.find((series) => series.key === key)?.data ?? []);
    const failing = count('failing');
    const failingText = failing ? `; ${failing} failing` : '';
    return `${count('healthy')} of ${total} enabled integrations are healthy${failingText}.`;
  }
  const peak = totals.indexOf(Math.max(...totals));
  const peakLabel = axisLabel(spec, spec.labels[peak] ?? '');
  if (spec.axis === 'date') {
    const top = [...spec.series].sort((a, b) => sum(b.data) - sum(a.data))[0];
    const lead = spec.series.length > 1 && top ? ` Most in ${top.label} (${fmt(sum(top.data))}).` : '';
    return `${fmt(total)} in ${spec.labels.length} days; busiest day ${peakLabel} with ${fmt(totals[peak] ?? 0)}.${lead}`;
  }
  const top = totals[peak] ?? 0;
  const ties = totals.filter((value) => value === top).length;
  if (ties > 1) return `${ties} categories tie for the most, with ${fmt(top)} each (${fmt(total)} in total).`;
  return `${peakLabel} has the most: ${fmt(top)} of ${fmt(total)} (${Math.round((top / total) * 100)}%).`;
}
