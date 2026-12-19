import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ColorModeProvider } from '../colorMode.tsx';
import { formatDate, formatValue } from '../format.ts';
import type { ChartSpec } from '../types.ts';
import { KpiTiles } from './KpiTiles.tsx';
import { ChartGrid, SpecChart } from './SpecChart.tsx';
import { axisLabel, SERIES_COLORS, SERIES_COLORS_DARK, seriesColor, summarize } from './chartTheme.ts';

type Drawn = { kind: string; data: { labels: string[]; datasets: Array<Record<string, unknown>> }; options: Record<string, any>; 'aria-label'?: string };
const drawn: Drawn[] = [];

// Chart.js cannot draw in jsdom: record what each chart is given instead.
vi.mock('react-chartjs-2', () => {
  const stub = (kind: string) => (props: Omit<Drawn, 'kind'>) => {
    drawn.push({ kind, ...props });
    return <canvas role="img" aria-label={props['aria-label']} data-kind={kind} />;
  };
  return { Line: stub('line'), Bar: stub('bar'), Doughnut: stub('doughnut') };
});

const spec = (extra: Partial<ChartSpec> = {}): ChartSpec => ({
  id: 'c', title: 'Deals by stage', description: 'Count per stage', type: 'bar', axis: 'category',
  labels: ['New', 'Won'], series: [{ key: 'count', label: 'Deals', data: [3, 1] }], format: 'number', ...extra,
});

const last = () => drawn.at(-1)!;
const show = (chart: ChartSpec, mode: 'light' | 'dark' = 'light') => render(<ColorModeProvider initial={mode}><SpecChart spec={chart} /></ColorModeProvider>);

describe('SpecChart', () => {
  it('draws bars with a value axis and tooltips in the chart\'s format', () => {
    show(spec({ format: 'currency', currency: 'EUR' }));
    expect(screen.getByRole('img', { name: /^Deals by stage\. New has the most/ })).toBeInTheDocument();
    const { kind, data, options } = last();
    expect(kind).toBe('bar');
    expect(data.datasets[0]).toMatchObject({ label: 'Deals', data: [3, 1], backgroundColor: SERIES_COLORS[0] });
    expect(options.plugins.legend.display).toBe(false);
    expect(options.interaction.mode).toBe('index');
    expect(options.animation).toBeUndefined();
    expect(options.scales.x.ticks.maxTicksLimit).toBe(12);
    expect(options.scales.y.ticks.callback('1200')).toBe(formatValue(1200, 'currency', 'EUR'));
    expect(options.plugins.tooltip.callbacks.label({ dataset: { label: 'Deals' }, raw: 3, label: 'New' })).toBe(`Deals: ${formatValue(3, 'currency', 'EUR')}`);
    expect(options.plugins.tooltip.callbacks.label({ dataset: {}, raw: 3, label: 'New' })).toBe(`: ${formatValue(3, 'currency', 'EUR')}`);
  });

  it('draws lines over dates with a legend for several series, in dark colours', () => {
    show(spec({ type: 'line', axis: 'date', labels: ['2026-12-01', '2026-12-02'], series: [{ key: 'a', label: 'A', data: [1, 2] }, { key: 'b', label: 'B', data: [3, 4] }] }), 'dark');
    const { kind, data, options } = last();
    expect(kind).toBe('line');
    expect(data.labels).toEqual([formatDate('2026-12-01'), formatDate('2026-12-02')]);
    expect(data.datasets[0]).toMatchObject({ borderColor: SERIES_COLORS_DARK[0], fill: false });
    expect(data.datasets[1]).toMatchObject({ borderColor: SERIES_COLORS_DARK[1] });
    expect(options.plugins.legend.display).toBe(true);
    expect(options.scales.x.ticks.maxTicksLimit).toBe(8);
  });

  it('fills the box around it on a TV, with labels that grow with the text', () => {
    const big = (chart: ChartSpec) => render(<ColorModeProvider initial="light"><SpecChart spec={chart} height="fill" /></ColorModeProvider>);
    document.documentElement.style.fontSize = '40px';
    big(spec());
    expect(last().options.font).toEqual({ size: 34 });
    document.documentElement.style.fontSize = '';
    big(spec());
    expect(last().options.font).toEqual({ size: 14 });
    big(spec({ labels: [], series: [{ key: 'count', label: 'Deals', data: [] }] }));
    expect(screen.getByText('Add records to see this chart.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Table' })).not.toBeInTheDocument();
  });

  it('fills a single line', () => {
    show(spec({ type: 'line' }));
    expect(last().data.datasets[0]).toMatchObject({ fill: true });
  });

  it('draws a doughnut of up to six parts, naming the part in the tooltip', () => {
    show(spec({ type: 'doughnut' }));
    const { kind, data, options } = last();
    expect(kind).toBe('doughnut');
    expect(data.datasets[0]).toMatchObject({ backgroundColor: [SERIES_COLORS[0], SERIES_COLORS[1]] });
    expect(options).toMatchObject({ cutout: '62%', scales: {}, interaction: { mode: 'nearest' }, plugins: { legend: { display: true } } });
    expect(options.plugins.tooltip.callbacks.label({ dataset: { label: 'Deals' }, raw: 1, label: 'Won' })).toBe(`Won: ${formatValue(1, 'number')}`);
  });

  it('draws bars instead of a doughnut of more than six parts', () => {
    const labels = ['a', 'b', 'c', 'd', 'e', 'f', 'g'];
    show(spec({ type: 'doughnut', labels, series: [{ key: 'n', label: 'N', data: [1, 2, 3, 4, 5, 6, 7] }] }));
    expect(last().kind).toBe('bar');
  });

  it('does not animate for people who prefer less motion', () => {
    vi.spyOn(window, 'matchMedia').mockImplementation((query: string) => ({ matches: query.includes('reduced-motion'), media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList);
    show(spec());
    expect(last().options.animation).toBe(false);
  });

  it('switches to a table and back, with 0 for missing values', async () => {
    const user = userEvent.setup();
    show(spec({ axis: 'date', labels: ['2026-12-01', '2026-12-02'], series: [{ key: 'n', label: 'Signups', data: [5] }] }));
    await user.click(screen.getByRole('button', { name: 'Table' }));
    const table = screen.getByRole('table');
    expect(within(table).getByRole('columnheader', { name: 'Date' })).toBeInTheDocument();
    expect(within(table).getByRole('columnheader', { name: 'Signups' })).toBeInTheDocument();
    const rows = within(table).getAllByRole('row');
    expect(within(rows[2]!).getAllByRole('cell')[1]).toHaveTextContent('0');
    await user.click(screen.getByRole('button', { name: 'Chart' }));
    expect(screen.queryByRole('table')).not.toBeInTheDocument();
    expect(screen.getByRole('img')).toBeInTheDocument();
  });

  it('names categories in the table', async () => {
    show(spec());
    await userEvent.click(screen.getByRole('button', { name: 'Table' }));
    expect(screen.getByRole('columnheader', { name: 'Category' })).toBeInTheDocument();
  });

  it('asks for records when there is nothing to draw', () => {
    show(spec({ series: [{ key: 'n', label: 'N', data: [0, 0] }] }));
    expect(screen.getByText('No data yet.')).toBeInTheDocument();
    expect(screen.getByText('Add records to see this chart.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Table' })).not.toBeInTheDocument();
  });

  it('lays charts out in a grid and numbers out as tiles', () => {
    render(<ColorModeProvider initial="light"><ChartGrid charts={[spec({ id: 'a', title: 'First' }), spec({ id: 'b', title: 'Second' })]} /></ColorModeProvider>);
    expect(screen.getByText('First')).toBeInTheDocument();
    expect(screen.getByText('Second')).toBeInTheDocument();
    render(<KpiTiles kpis={[{ id: 'k', label: 'Revenue', value: 25_000, format: 'currency', currency: 'EUR', hint: 'This month' }]} />);
    expect(screen.getByTitle(formatValue(25_000, 'currency', 'EUR'))).toHaveTextContent(formatValue(25_000, 'currency', 'EUR', true));
    expect(screen.getByText('This month')).toBeInTheDocument();
  });
});

describe('chart theme', () => {
  it('wraps around the colour slots, even for odd indexes', () => {
    expect(seriesColor(SERIES_COLORS.length)).toBe(SERIES_COLORS[0]);
    expect(seriesColor(-1)).toBe(SERIES_COLORS[0]);
    expect(seriesColor(-1, 'dark')).toBe(SERIES_COLORS_DARK[0]);
    expect(axisLabel(spec(), 'New')).toBe('New');
  });

  it('sums up each kind of chart in a sentence', () => {
    const n = (v: number) => formatValue(v, 'number');
    expect(summarize(spec({ series: [{ key: 'n', label: 'N', data: [2, 2] }] }))).toBe(`2 categories tie for the most, with ${n(2)} each (${n(4)} in total).`);
    expect(summarize(spec({ format: 'percent', series: [{ key: 'n', label: 'N', data: [0.1, 0.4] }] }))).toBe(`Highest: Won at ${formatValue(0.4, 'percent')}.`);
    expect(summarize(spec({ axis: 'date', labels: ['2026-12-01', '2026-12-02'], series: [{ key: 'n', label: 'N', data: [1] }] })))
      .toBe(`${n(1)} in 2 days; busiest day ${formatDate('2026-12-01')} with ${n(1)}.`);
    expect(summarize(spec())).toBe(`New has the most: ${n(3)} of ${n(4)} (75%).`);
  });

  it('copes with values that are not numbers', () => {
    const bad = { series: [{ key: 'n', label: 'N', data: [Number.NaN, 1] }] };
    // NaN has no peak, so no label is named and the peak counts as 0.
    expect(summarize(spec({ ...bad, format: 'percent' }))).toBe(`Highest:  at ${formatValue(0, 'percent')}.`);
    expect(summarize(spec({ ...bad, axis: 'date' }))).toBe(`— in 2 days; busiest day  with ${formatValue(0, 'number')}.`);
    expect(summarize(spec(bad))).toBe(` has the most: ${formatValue(0, 'number')} of — (NaN%).`);
  });
});
