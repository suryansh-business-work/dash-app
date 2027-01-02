import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import { DatePickerLayer, readValue } from './DatePickerLayer.tsx';

function Field({ type, start = '', ...rest }: Readonly<{ type: string; start?: string; min?: string; max?: string; disabled?: boolean; readOnly?: boolean }>) {
  const [value, setValue] = useState(start);
  return (
    <>
      <input aria-label="Field" type={type} value={value} onChange={(e) => setValue(e.target.value)} {...rest} />
      <output>{value}</output>
      <DatePickerLayer />
    </>
  );
}

const field = () => screen.getByLabelText('Field') as HTMLInputElement;
const gone = () => waitFor(() => expect(screen.queryByRole('presentation')).toBeNull());
const press = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

describe('readValue', () => {
  it('reads what each input holds and refuses the rest', () => {
    expect(readValue('2027-01-05T18:30:00', 'datetime-local')).toEqual(new Date(2027, 0, 5, 18, 30));
    expect(readValue('2027-03', 'month')).toEqual(new Date(2027, 2, 1));
    expect(readValue('', 'date')).toBeUndefined();
  });
});

describe('DatePickerLayer', () => {
  it('opens the calendar for a day, keeps within its limits and writes the chosen day at once', async () => {
    render(<Field type="date" start="2027-01-05" min="2027-01-03" max="2027-01-20" />);
    expect(fireEvent.click(field())).toBe(false);
    expect((screen.getByRole('gridcell', { name: '2' }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole('gridcell', { name: '12' }));
    await gone();
    expect(screen.getByText('2027-01-12')).toBeTruthy();
  });

  it('empties the input with Clear and leaves it alone with Cancel or Escape', async () => {
    render(<Field type="date" start="2027-01-05" />);
    fireEvent.click(field());
    press('Cancel');
    await gone();
    fireEvent.click(field());
    fireEvent.keyDown(screen.getAllByRole('presentation')[0]!, { key: 'Escape' });
    await gone();
    expect(field().value).toBe('2027-01-05');
    fireEvent.click(field());
    press('Clear');
    await gone();
    expect(field().value).toBe('');
  });

  it('writes a day and a time only with OK', async () => {
    render(<Field type="datetime-local" start="2027-01-05T18:30" />);
    fireEvent.click(field());
    fireEvent.click(screen.getByRole('gridcell', { name: '12' }));
    fireEvent.click(screen.getByRole('option', { name: '45 minutes' }));
    expect(field().value).toBe('2027-01-05T18:30');
    press('OK');
    await gone();
    expect(field().value).toBe('2027-01-12T18:45');
  });

  it('shows a clock for a time, and waits for a choice when the input is empty', async () => {
    render(<Field type="time" />);
    fireEvent.click(field());
    expect((screen.getByRole('button', { name: 'OK' }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole('option', { name: '9 hours' }));
    press('OK');
    await gone();
    expect(field().value).toMatch(/^(09|21):/);
  });

  it('shows the months for a month', async () => {
    render(<Field type="month" start="2027-03" />);
    fireEvent.click(field());
    fireEvent.click(screen.getByRole('radio', { name: /June|Jun/ }));
    await gone();
    expect(field().value).toBe('2027-06');
  });

  it('leaves other inputs and ones that may not change to the browser', () => {
    const { unmount } = render(<Field type="text" />);
    expect(fireEvent.click(field())).toBe(true);
    unmount();
    render(<Field type="date" disabled />);
    fireEvent.click(field());
    expect(screen.queryByRole('presentation')).toBeNull();
  });

  it('leaves a read-only input alone', () => {
    render(<Field type="date" readOnly />);
    fireEvent.click(field());
    expect(screen.queryByRole('presentation')).toBeNull();
  });
});
