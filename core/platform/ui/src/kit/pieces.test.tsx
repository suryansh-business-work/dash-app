import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { renderPage } from '../testing.tsx';
import { act, Line, Lines, Loaded, Page, Side } from './pieces.tsx';

describe('page pieces', () => {
  it('runs a button’s work and says how it went', async () => {
    renderPage(<div />);
    await expect(act(() => Promise.resolve(), 'Saved.')).resolves.toBe(true);
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    await expect(act(() => Promise.reject(new Error('No room left.')), 'Saved.')).resolves.toBe(false);
    expect(await screen.findByText('No room left.')).toBeInTheDocument();
  });

  it('shows the load, the wait and the problem with a retry', async () => {
    const reload = vi.fn();
    const { rerender } = renderPage(<Loaded state={{ data: null, error: null, loading: true, reload }}>{(d: string) => d}</Loaded>);
    expect(screen.getByRole('progressbar')).toBeInTheDocument();
    rerender(<Loaded state={{ data: 'Tower A', error: null, loading: false, reload }}>{(d: string) => <p>{d}</p>}</Loaded>);
    expect(screen.getByText('Tower A')).toBeInTheDocument();
    rerender(<Loaded state={{ data: null, error: new Error('Gone.'), loading: false, reload }}>{(d: string) => d}</Loaded>);
    expect(screen.getByText('Gone.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: /try again|retry/i }));
    expect(reload).toHaveBeenCalled();
  });

  it('frames a page and lists lines, or says there are none', () => {
    renderPage(
      <Page title="Units" description="All of them" actions={<button type="button">Add</button>}>
        <Side columns={3}>
          <Lines title="Open" empty="Nothing open.">{[<Line key="a" main="A-101" detail="2 BHK" end={<span>Held</span>} />, <Line key="b" main="A-102" />]}</Lines>
          <Lines title="Closed" empty="Nothing closed.">{[]}</Lines>
        </Side>
      </Page>,
    );
    expect(screen.getByRole('heading', { name: 'Units' })).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Open' }).children).toHaveLength(2);
    expect(screen.getByText('2 BHK')).toBeInTheDocument();
    expect(screen.getByText('Nothing closed.')).toBeInTheDocument();
  });
});
