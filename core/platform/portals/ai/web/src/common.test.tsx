import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { count, DailyBars, GroupTable, ms, pct, RunChip, usd, when } from './common.tsx';
import { days, group } from './fixtures.ts';

describe('number formats', () => {
  it('shows a dash for missing figures', () => {
    expect(usd(null)).toBe('—');
    expect(usd(undefined)).toBe('—');
    expect(count(null)).toBe('—');
    expect(pct(undefined)).toBe('—');
    expect(ms(null)).toBe('—');
    expect(ms(0)).toBe('—');
    expect(when(null)).toBe('—');
  });

  it('formats money, counts and times', () => {
    expect(usd(0)).toBe('$0.00');
    expect(usd(0.00036)).toBe('$0.000360');
    expect(usd(1234.5)).toBe('$1,234.50');
    expect(count(1234.4)).toBe('1,234');
    expect(pct(12)).toBe('12%');
    expect(ms(1500)).toBe('1.5 s');
    expect(ms(820.4)).toBe('820 ms');
  });
});

describe('run chip', () => {
  it('names known runs and shows unknown ones as they are', () => {
    render(<><RunChip status="waiting-reply" /><RunChip status="queued" /><RunChip status="handed-over" /></>);
    expect(screen.getByText('Handed to a person')).toBeInTheDocument();
    expect(screen.getByText('Waiting for a reply')).toBeInTheDocument();
    expect(screen.getByText('queued')).toBeInTheDocument();
  });
});

/** How high the bar of one day is drawn; empty for a day without one. */
const bar = (day: Element) => {
  const drawn = day.querySelector('[aria-hidden]');
  return drawn ? getComputedStyle(drawn).height : '';
};

describe('daily bars', () => {
  it('says when there were no calls', () => {
    render(<DailyBars days={days(2).map((d) => ({ ...d, calls: 0 }))} />);
    expect(screen.getByText('No calls in this period.')).toBeInTheDocument();
  });

  it('draws the calls when nothing had a cost, and no bar for a day without calls', () => {
    render(<DailyBars label="Calls per day" days={days(2).map((d) => ({ ...d, costUsd: 0 }))} />);
    const bars = screen.getByRole('list', { name: 'Calls per day' }).children;
    expect(bars).toHaveLength(2);
    expect(bar(bars[0]!)).toBe('');
    expect(bar(bars[1]!)).toBe('100%');
  });

  it('draws bars against the dearest day', () => {
    render(<DailyBars days={days(3)} />);
    const bars = screen.getByRole('list', { name: 'Cost per day' }).children;
    expect(bar(bars[2]!)).toBe('100%');
    expect(bar(bars[1]!)).toBe('50%');
  });
});

describe('group table', () => {
  it('names rows by name, then key, then "Not set", and shows no failures as 0', () => {
    render(<GroupTable label="Groups" first="Thing" rows={[
      group('k1', { name: '' }),
      group('', { name: '', failedCalls: 0 }),
    ]} />);
    const rows = within(screen.getByRole('table', { name: 'Groups' })).getAllByRole('row');
    expect(rows[1]).toHaveTextContent('k1');
    expect(rows[1]).toHaveTextContent('1 (10%)');
    expect(rows[2]).toHaveTextContent('Not set');
    expect(within(rows[2]!).getAllByRole('cell')[2]).toHaveTextContent(/^0$/);
  });
});
