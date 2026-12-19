import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Flow, Idea } from './api.ts';
import { API, flow } from './fixtures.ts';
import { Ideas } from './Ideas.tsx';

const PATH = `${API}/flows/w1/ideas`;
const idea = (id: string, over: Partial<Idea> = {}): Idea => ({
  id, title: `Idea ${id}`, detail: 'Two of three runs failed here.', impact: 'high', status: 'new', by: 'dev@acme.com', revision: null, at: '2026-12-02T10:00:00Z', ...over,
});

function show(items: unknown, f: Flow = flow(), routes: Record<string, unknown> = {}) {
  const api = mockApi({ [`GET ${PATH}`]: Array.isArray(items) ? { items } : items, ...routes });
  const onSaved = vi.fn();
  renderPage(<Ideas flow={f} org="acme" onSaved={onSaved} />);
  return { api, onSaved };
}

describe('ideas', () => {
  it('are asked for, applied and put aside', async () => {
    const next = flow({ revision: 4 });
    const { api, onSaved } = show([], flow(), { [`POST ${PATH}`]: { items: [] }, [`POST ${PATH}/1`]: next, [`DELETE ${PATH}/2`]: { items: [] } });
    expect(await screen.findByText(/^No ideas yet/)).toBeInTheDocument();
    api.set(`GET ${PATH}`, { items: [idea('1'), idea('2', { impact: 'low' })] });
    await userEvent.click(screen.getByRole('button', { name: 'Ask AI for ideas' }));
    expect(await screen.findByText('Helps a little')).toBeInTheDocument();
    api.set(`GET ${PATH}`, { items: [idea('1', { status: 'applied', revision: 4 }), idea('2', { impact: 'medium' })] });
    await userEvent.click(screen.getByRole('button', { name: 'Apply: Idea 1' }));
    expect(await screen.findByText(/^In version 4/)).toBeInTheDocument();
    expect(onSaved).toHaveBeenCalledWith(next);
    api.set(`GET ${PATH}`, { items: [idea('1', { status: 'applying' }), idea('2', { status: 'dismissed' })] });
    await userEvent.click(screen.getByRole('button', { name: 'Put aside: Idea 2' }));
    expect(await screen.findByText('Put aside.')).toBeInTheDocument();
    expect(screen.getByText('It is being drawn.')).toBeInTheDocument();
    expect(api.to(`DELETE ${PATH}/2`)).toHaveLength(1);
  });

  it('stay usable when AI cannot draw one', async () => {
    const { onSaved } = show([idea('1')], flow(), { [`POST ${PATH}/1`]: { status: 502, body: { error: 'AI could not draw this.' } } });
    await userEvent.click(await screen.findByRole('button', { name: 'Apply: Idea 1' }));
    expect(await screen.findByText('AI could not draw this.')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Apply: Idea 1' })).toBeEnabled());
    expect(onSaved).not.toHaveBeenCalled();
  });

  it('are only to read for others', async () => {
    show([idea('1')], flow({ may: { edit: false, manage: false, run: true } }));
    expect(await screen.findByText('Idea 1')).toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });

  it('say what went wrong', async () => {
    const { api } = show({ status: 500, body: { error: 'Broken' } });
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    api.set(`GET ${PATH}`, { items: [idea('1')] });
    await userEvent.click(screen.getByRole('button', { name: /again|retry/i }));
    expect(await screen.findByText('Idea 1')).toBeInTheDocument();
  });
});
