import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { PickedFiles } from './PickedFiles.tsx';

const files = [{ id: 1, name: 'front.png', key: 'k1' }, { id: 2, name: 'back.png' }];
const input = () => document.querySelector('input[type="file"]') as HTMLInputElement;

it('shows the label, the accepted types and the help, and has no list while nothing is picked', () => {
  render(<PickedFiles label="Add pictures" accept="image/png" multiple files={[]} onPick={vi.fn()} onTakeOff={vi.fn()} hint="Up to 3 files." />);
  expect(screen.getByText('Add pictures')).toBeInTheDocument();
  expect(input()).toHaveAttribute('accept', 'image/png');
  expect(input()).toHaveAttribute('multiple');
  expect(screen.queryByRole('list')).toBeNull();
  expect(screen.getByText('Up to 3 files.')).not.toHaveAttribute('role');
});

it('hands the picked files over and clears the input so the same file can be picked again', () => {
  const onPick = vi.fn();
  render(<PickedFiles label="Add" accept="image/png" files={[]} onPick={onPick} onTakeOff={vi.fn()} />);
  expect(input()).not.toHaveAttribute('multiple');
  const file = new File(['x'], 'a.png', { type: 'image/png' });
  fireEvent.change(input(), { target: { files: [file] } });
  expect(onPick).toHaveBeenCalledWith([file]);
});

it('lists the files, tells which are still sending and takes one off', async () => {
  const onTakeOff = vi.fn();
  render(<PickedFiles label="Add" accept="image/png" files={files} onPick={vi.fn()} onTakeOff={onTakeOff} />);
  expect(screen.getByRole('list', { name: 'Added files' })).toBeInTheDocument();
  expect(screen.getByText('front.png')).toBeInTheDocument();
  expect(screen.getByText('back.png · sending…')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Take off back.png' }));
  expect(onTakeOff).toHaveBeenCalledWith(files[1]);
});

it('shows a problem as an alert in place of the help, and can lock adding and taking off', () => {
  render(<PickedFiles label="Add" accept="image/png" size="small" disabled locked files={files} onPick={vi.fn()} onTakeOff={vi.fn()} hint="Help" problem="a.png is too big." />);
  expect(screen.getByRole('alert')).toHaveTextContent('a.png is too big.');
  expect(screen.queryByText('Help')).toBeNull();
  expect(input()).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Take off front.png' })).toBeDisabled();
});

it('can be locked only against taking off while more files can still be added', () => {
  render(<PickedFiles label="Add" accept="image/png" files={files} onPick={vi.fn()} onTakeOff={vi.fn()} />);
  expect(input()).toBeEnabled();
  expect(screen.getByRole('button', { name: 'Take off front.png' })).toBeEnabled();
});

it('hands over nothing when the browser reports no files', () => {
  const onPick = vi.fn();
  render(<PickedFiles label="Add" accept="image/png" files={[]} onPick={onPick} onTakeOff={vi.fn()} />);
  fireEvent.change(input(), { target: { files: null } });
  expect(onPick).toHaveBeenCalledWith([]);
});
