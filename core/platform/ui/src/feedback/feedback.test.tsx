import { act, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ConfirmProvider, useConfirm, useConfirmOrNative, type ConfirmOptions } from './confirm.tsx';
import { notify, notifyError, notifySuccess, notifyWarning, ToastHost, useNotify } from './notify.tsx';
import { usePolling } from './usePolling.ts';

function Asker({ options, onAnswer }: Readonly<{ options: ConfirmOptions; onAnswer: (yes: boolean) => void }>) {
  const confirm = useConfirm();
  return <button type="button" onClick={() => void confirm(options).then(onAnswer)}>ask {options.title}</button>;
}

describe('ConfirmProvider and useConfirm', () => {
  it('resolves true on confirm and false on cancel, with the given labels and message', async () => {
    const answers: boolean[] = [];
    render(<ConfirmProvider><Asker options={{ title: 'Delete Asha?', message: 'This cannot be undone.', destructive: true }} onAnswer={(a) => answers.push(a)} /></ConfirmProvider>);
    await userEvent.click(screen.getByRole('button', { name: 'ask Delete Asha?' }));
    const dialog = screen.getByRole('dialog', { name: 'Delete Asha?' });
    expect(dialog).toHaveAccessibleDescription('This cannot be undone.');
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(answers).toEqual([true]));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'ask Delete Asha?' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(answers).toEqual([true, false]));
  });

  it('uses custom labels, a node message, and answers the first ask with no when a second comes', async () => {
    const first: boolean[] = [];
    const second: boolean[] = [];
    render(
      <ConfirmProvider>
        <Asker options={{ title: 'One', message: <strong>bold</strong> }} onAnswer={(a) => first.push(a)} />
        <Asker options={{ title: 'Two', confirmLabel: 'Go', cancelLabel: 'Stop' }} onAnswer={(a) => second.push(a)} />
      </ConfirmProvider>,
    );
    await userEvent.click(screen.getByRole('button', { name: 'ask One' }));
    expect(screen.getByText('bold')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Confirm' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'ask Two', hidden: true }));
    await waitFor(() => expect(first).toEqual([false]));
    expect(await screen.findByRole('button', { name: 'Stop' })).toBeInTheDocument();
    const go = screen.getByRole('button', { name: 'Go' });
    fireEvent.click(go);
    // A second click while the dialog closes has nobody left to answer.
    fireEvent.click(go);
    await waitFor(() => expect(second).toEqual([true]));
  });

  it('closes with Escape as a no', async () => {
    const answers: boolean[] = [];
    render(<ConfirmProvider><Asker options={{ title: 'Leave?' }} onAnswer={(a) => answers.push(a)} /></ConfirmProvider>);
    await userEvent.click(screen.getByRole('button', { name: 'ask Leave?' }));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(answers).toEqual([false]));
  });

  it('throws outside a provider; the native fallback uses window.confirm', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    expect(() => renderHook(() => useConfirm())).toThrow(/ConfirmProvider/);
    const native = vi.spyOn(window, 'confirm').mockReturnValueOnce(true).mockReturnValueOnce(false);
    const { result } = renderHook(() => useConfirmOrNative());
    await expect(result.current({ title: 'Sure?', message: 'Really.' })).resolves.toBe(true);
    await expect(result.current({ title: 'Sure?', message: <b>node</b> })).resolves.toBe(false);
    expect(native).toHaveBeenNthCalledWith(1, 'Sure?\n\nReally.');
    expect(native).toHaveBeenNthCalledWith(2, 'Sure?');
  });

  it('uses the provider when there is one', async () => {
    const { result } = renderHook(() => useConfirmOrNative(), { wrapper: ConfirmProvider });
    let answer: Promise<boolean> | undefined;
    act(() => { answer = result.current({ title: 'Archive?' }); });
    await userEvent.click(await screen.findByRole('button', { name: 'Confirm' }));
    await expect(answer).resolves.toBe(true);
  });
});

describe('notify and ToastHost', () => {
  it('shows toasts one after another with their severity and an action', async () => {
    const undo = vi.fn();
    render(<ToastHost />);
    act(() => {
      notify('');
      notifySuccess('Saved');
      notifyError('Broke', { action: { label: 'Undo', onClick: undo } });
    });
    expect(await screen.findByRole('status')).toHaveTextContent('Saved');
    await userEvent.click(document.body);
    expect(screen.getByRole('status')).toHaveTextContent('Saved');
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Broke');
    await userEvent.click(screen.getByRole('button', { name: 'Undo' }));
    expect(undo).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
  });

  it('takes a severity string, hides after its duration and ignores click-away', async () => {
    vi.useFakeTimers();
    render(<ToastHost />);
    act(() => { notify('Heads up', 'warning'); });
    expect(screen.getByRole('status')).toHaveTextContent('Heads up');
    fireEvent.click(document.body);
    act(() => { vi.advanceTimersByTime(3000); });
    expect(screen.getByRole('status')).toBeInTheDocument();
    act(() => { vi.advanceTimersByTime(2000); });
    act(() => { vi.runAllTimers(); });
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    act(() => { notifyWarning('Again', { duration: 1000 }); });
    expect(screen.getByRole('status')).toHaveTextContent('Again');
    vi.useRealTimers();
  });

  it('gives the same functions as a hook', () => {
    const { result } = renderHook(() => useNotify());
    expect(result.current.notify).toBe(notify);
    expect(result.current.notifyError).toBe(notifyError);
  });
});

describe('usePolling', () => {
  afterEach(() => {
    vi.useRealTimers();
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' });
  });

  const setHidden = (hidden: boolean) => {
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: hidden ? 'hidden' : 'visible' });
    document.dispatchEvent(new Event('visibilitychange'));
  };

  it('runs every interval (at least a second), immediately when asked, and stops when disabled', async () => {
    vi.useFakeTimers();
    const fn = vi.fn();
    const { rerender, unmount } = renderHook(({ enabled }) => usePolling(fn, { intervalMs: 10, immediate: true, enabled }), { initialProps: { enabled: true } });
    expect(fn).toHaveBeenCalledTimes(1);
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
    expect(fn).toHaveBeenCalledTimes(2);
    rerender({ enabled: false });
    await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
    expect(fn).toHaveBeenCalledTimes(2);
    unmount();
  });

  it('pauses while hidden, catches up when shown, and never overlaps a slow run', async () => {
    vi.useFakeTimers();
    let release: () => void = () => undefined;
    const fn = vi.fn(() => new Promise<void>((resolve) => { release = resolve; }));
    const { unmount } = renderHook(() => usePolling(fn, { intervalMs: 1000 }));
    setHidden(true);
    await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    expect(fn).not.toHaveBeenCalled();
    act(() => setHidden(false));
    expect(fn).toHaveBeenCalledTimes(1);
    // Still running: neither the visibility event nor the timer starts another.
    act(() => setHidden(false));
    expect(fn).toHaveBeenCalledTimes(1);
    await act(async () => { release(); await Promise.resolve(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
    expect(fn).toHaveBeenCalledTimes(2);
    // Stopped while a run is in flight: nothing is scheduled after it ends.
    unmount();
    await act(async () => { release(); await vi.advanceTimersByTimeAsync(5000); });
    expect(fn).toHaveBeenCalledTimes(2);
  });

  it('keeps polling while hidden when asked, and survives a failing callback', async () => {
    vi.useFakeTimers();
    const fn = vi.fn(() => { throw new Error('down'); });
    setHidden(true);
    const { unmount } = renderHook(() => usePolling(fn, { intervalMs: 1000, whileHidden: true }));
    await act(async () => { await vi.advanceTimersByTimeAsync(2000); });
    expect(fn).toHaveBeenCalledTimes(2);
    unmount();
  });
});
