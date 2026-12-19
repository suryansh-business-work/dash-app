import { act, fireEvent, render, screen } from '@testing-library/react';
import { InstallApp } from './InstallApp.tsx';

test('the shop is kept as an app once the browser offers it', () => {
  const { unmount } = render(<InstallApp />);
  const button = () => screen.queryByRole('button', { name: 'Keep the shop as an app' });
  const prompt = vi.fn(() => Promise.resolve({ outcome: 'dismissed' }));
  const offer = () => {
    const event = Object.assign(new Event('beforeinstallprompt', { cancelable: true }), { prompt });
    act(() => { window.dispatchEvent(event); });
    return event;
  };
  expect(button()).not.toBeInTheDocument();
  expect(offer().defaultPrevented).toBe(true);
  fireEvent.click(button()!);
  expect(prompt).toHaveBeenCalledTimes(1);
  expect(button()).not.toBeInTheDocument();
  offer();
  expect(button()).toBeInTheDocument();
  act(() => { window.dispatchEvent(new Event('appinstalled')); });
  expect(button()).not.toBeInTheDocument();
  unmount();
  expect(offer().defaultPrevented).toBe(false);
});
