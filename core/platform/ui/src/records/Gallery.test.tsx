import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { FileValue } from '../types.ts';
import { FileChips } from './FileChips.tsx';

const photo = (id: string): FileValue => ({ id, name: `${id}.png`, mime: 'image/png', size: 100 });
const doc: FileValue = { id: 'd', name: 'notes.pdf', mime: 'application/pdf', size: 100 };

describe('Gallery', () => {
  it('opens the photos of a record large, one at a time, and goes around', async () => {
    const outer = vi.fn();
    render(<div onClick={outer}><FileChips files={[photo('a'), doc, photo('b'), photo('c')]} org="acme" /></div>);
    fireEvent.click(screen.getByRole('button', { name: 'Photo gallery (3)' }));
    expect(outer).not.toHaveBeenCalled();
    expect(screen.getByRole('heading', { name: 'a.png (1/3)' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'a.png' })).toHaveAttribute('src', '/api/o/acme/files/a');
    fireEvent.click(screen.getByRole('button', { name: 'Next photo' }));
    expect(screen.getByRole('heading', { name: 'b.png (2/3)' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'c.png' }));
    expect(screen.getByRole('heading', { name: 'c.png (3/3)' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'c.png' })).toHaveAttribute('aria-current', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Next photo' }));
    expect(screen.getByRole('heading', { name: 'a.png (1/3)' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Previous photo' }));
    expect(screen.getByRole('heading', { name: 'c.png (3/3)' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(outer).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Photo gallery (3)' }));
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('is offered for several photos only, in an organization, and not while files are being edited', () => {
    const { rerender } = render(<FileChips files={[photo('a'), doc]} org="acme" />);
    expect(screen.queryByRole('button', { name: /Photo gallery/ })).not.toBeInTheDocument();
    rerender(<FileChips files={[photo('a'), photo('b')]} org={null} />);
    expect(screen.queryByRole('button', { name: /Photo gallery/ })).not.toBeInTheDocument();
    rerender(<FileChips files={[photo('a'), photo('b')]} org="acme" onDelete={vi.fn()} />);
    expect(screen.queryByRole('button', { name: /Photo gallery/ })).not.toBeInTheDocument();
    rerender(<FileChips files={[photo('a'), photo('b')]} org="acme" />);
    expect(screen.getByRole('button', { name: 'Photo gallery (2)' })).toBeInTheDocument();
  });
});
