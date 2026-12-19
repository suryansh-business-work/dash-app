import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useRef } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { HorizontalBarChart } from './HorizontalBarChart.tsx';
import { Tour, useTour, type TourStep } from './Tour.tsx';

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
});

function Guided({ id = 'demo' }: Readonly<{ id?: string }>) {
  const one = useRef<HTMLButtonElement | null>(null);
  const two = useRef<HTMLButtonElement | null>(null);
  const tour = useTour(id);
  const steps: TourStep[] = [
    { target: one, title: 'First', body: 'Start here.' },
    { target: two, title: 'Second', body: 'Then here.' },
  ];
  return (
    <>
      <button ref={one} type="button">One</button>
      <button ref={two} type="button">Two</button>
      <button type="button" onClick={tour.start}>Replay</button>
      <Tour steps={steps} step={tour.step} go={tour.go} />
    </>
  );
}

describe('Tour', () => {
  it('goes back a step, and Skip ends it for good', async () => {
    render(<Guided />);
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'First' })).getByRole('button', { name: 'Next' }));
    const second = await screen.findByRole('dialog', { name: 'Second' });
    expect(within(second).getByText('Step 2 of 2')).toBeInTheDocument();
    await userEvent.click(within(second).getByRole('button', { name: 'Back' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'First' })).getByRole('button', { name: 'Skip' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(localStorage.getItem('dashapp.tour.demo')).toBe('done');
  });

  it('closes on Escape, and still closes when the browser cannot remember it', async () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('private mode'); });
    render(<Guided id="private" />);
    await screen.findByRole('dialog', { name: 'First' });
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Replay' }));
    expect(await screen.findByRole('dialog', { name: 'First' })).toBeInTheDocument();
  });
});

describe('HorizontalBarChart, more', () => {
  it('shows the description under the title', () => {
    render(<HorizontalBarChart title="Classifications" description="Leads scored this month" rows={[{ label: 'Hot', count: 1 }]} seriesLabel="Leads" summary="Hot: 1" emptyText="None" />);
    expect(screen.getByText('Leads scored this month')).toBeInTheDocument();
  });
});
