import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import Dialog from '@mui/material/Dialog';
import DialogContent from '@mui/material/DialogContent';
import { ThemeProvider } from '@mui/material/styles';
import { theme } from '../theme.ts';
import { DialogArea, ScrollBox } from './ScrollBox.tsx';

/** jsdom has no layout: give every box this much content in this much room. */
function layout(size: { scrollWidth?: number; scrollHeight?: number }) {
  for (const [key, value] of Object.entries({ clientWidth: 100, clientHeight: 100, scrollWidth: 100, scrollHeight: 100, ...size })) {
    vi.spyOn(HTMLElement.prototype, key as 'clientWidth', 'get').mockReturnValue(value);
  }
}

let resized: () => void = () => {};
const observe = () => vi.stubGlobal('ResizeObserver', class {
  constructor(callback: () => void) { resized = callback; }
  observe() {}
  disconnect() {}
});

afterEach(() => vi.unstubAllGlobals());

describe('ScrollBox', () => {
  it('counts no control of a disabled group as a way in', () => {
    observe();
    layout({ scrollHeight: 300 });
    render(<ScrollBox label="Record"><fieldset disabled><button type="button" tabIndex={0}>More</button><div tabIndex={0}>Stage</div></fieldset></ScrollBox>);
    expect(screen.getByRole('group', { name: 'Record' })).toHaveAttribute('tabindex', '0');
  });

  it('is a named tab stop only while there is something to scroll', () => {
    observe();
    layout({ scrollWidth: 300 });
    render(<ScrollBox label="Prices" sx={{ p: 1 }}><p>Wide</p></ScrollBox>);
    const box = screen.getByRole('group', { name: 'Prices' });
    expect(box).toHaveAttribute('tabindex', '0');
    layout({});
    act(() => resized());
    expect(screen.queryByRole('group')).not.toBeInTheDocument();
    expect(screen.getByText('Wide').parentElement).not.toHaveAttribute('tabindex');
    layout({ scrollHeight: 300 });
    act(() => resized());
    expect(screen.getByRole('group', { name: 'Prices' })).toBeInTheDocument();
  });

  it('leaves the tab stops to its content when there are some', () => {
    layout({ scrollWidth: 300 });
    render(<ScrollBox label="Prices" sx={[{ p: 1 }]}><a href="/prices">Prices</a></ScrollBox>);
    expect(screen.queryByRole('group')).not.toBeInTheDocument();
  });
});

describe('a dialog', () => {
  it('can be scrolled with the arrow keys when it is long and holds nothing to tab to', () => {
    layout({ scrollHeight: 300 });
    const view = render(
      <ThemeProvider theme={theme}>
        <Dialog open aria-labelledby="t"><h2 id="t">Terms</h2><DialogContent dividers><p>Long</p></DialogContent></Dialog>
      </ThemeProvider>,
    );
    expect(screen.getByRole('group', { name: 'Terms' })).toHaveAttribute('tabindex', '0');
    view.rerender(<DialogArea><p>Outside of a dialog</p></DialogArea>);
    expect(screen.getByRole('group')).not.toHaveAttribute('aria-labelledby');
    layout({});
    render(<DialogArea><p>Short</p></DialogArea>);
    expect(screen.getByText('Short').parentElement).not.toHaveAttribute('tabindex');
  });
});
