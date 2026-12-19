import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Drawing, Flow } from './api.ts';
import { Builder } from './Builder.tsx';
import { API, catalog, drawing, figures, fill, flow, drawn, pick, step } from './fixtures.ts';

const SAVE = `PUT ${API}/flows/w1/drawing`;
const card = (name: string | RegExp) => (typeof name === 'string' ? drawn(name) : screen.getByRole('button', { name }));
const cards = () => within(screen.getByRole('group', { name: 'Drawing' })).getAllByRole('button').filter((b) => b.hasAttribute('aria-pressed')).map((b) => b.querySelector('p')!.textContent);
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

function show(f: Flow = flow(), routes: Record<string, unknown> = {}) {
  const api = mockApi({ [SAVE]: (c: { body: unknown }) => flow({ revision: 4, drawing: (c.body as { drawing: Drawing }).drawing, issues: [] }), ...routes });
  const [onSaved, onDirty] = [vi.fn(), vi.fn()];
  const view = renderPage(<Builder flow={f} catalog={catalog} org="acme" onSaved={onSaved} onDirty={onDirty} />);
  return { api, onSaved, onDirty, line: (id: string) => view.container.querySelector(`[data-edge="${id}"]`) };
}
const add = async (kind: string) => {
  await userEvent.click(screen.getByRole('button', { name: 'Add a step' }));
  await userEvent.click(screen.getByRole('menuitem', { name: kind }));
};
const sent = (api: ReturnType<typeof mockApi>) => (api.to(SAVE)[0].body as { drawing: Drawing }).drawing;
const leaving = () => fireEvent(window, new Event('beforeunload', { cancelable: true }));

describe('the builder', () => {
  it('offers to trust a step that asks first', async () => {
    const trust = { items: [{ node: 'mail', trusted: false, changed: false, by: null, at: null, allowed: 2, refused: 0 }], revision: 3, mayChange: true };
    mockApi({ [`GET ${API}/flows/w1/trust`]: trust });
    const asks = drawing({ nodes: [step('start', 'start'), step('mail', 'change_record', { title: 'Move it', config: { portal: 'crm' } })], edges: [] });
    renderPage(<Builder flow={flow({ drawing: asks })} catalog={{ ...catalog, askFirst: ['crm'] }} org="acme" onSaved={vi.fn()} onDirty={vi.fn()} />);
    await userEvent.click(card('Move it'));
    expect(await screen.findByRole('switch', { name: /Trust this step/ })).toBeEnabled();
  });

  it('adds a step behind the picked one, opens its settings and saves with a note', async () => {
    const { api, onSaved, onDirty } = show();
    expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add a step' }));
    await userEvent.keyboard('{Escape}');
    await userEvent.click(card('Is it urgent?'));
    await add('Merge');
    expect(onDirty).toHaveBeenLastCalledWith(true);
    fill('Name of the step', 'Both');
    expect(cards()).toContain('Both');
    expect(leaving()).toBe(false);
    fill('What changed (optional)', 'A merge');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(SAVE)[0].body).toMatchObject({ base: 3, note: 'A merge' });
    expect(sent(api).edges).toContainEqual({ from: 'ask', exit: 'no', to: 'merge_3' });
    expect(onDirty).toHaveBeenLastCalledWith(false);
    expect(leaving()).toBe(true);
  });

  it('keeps the changes when saving fails', async () => {
    const { onSaved } = show(flow(), { [SAVE]: { status: 409, body: { error: 'Someone saved a newer version.' } } });
    await add('Merge');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Someone saved a newer version.')).toBeInTheDocument();
    expect(onSaved).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled();
  });

  it('undoes, redoes, tidies and throws everything away after a question', async () => {
    show(flow({ drawing: drawing({ nodes: [...drawing().nodes, step('late', 'merge', { title: 'Later', x: 60, y: 400 })] }) }));
    expect(screen.getByRole('button', { name: 'Undo' })).toBeDisabled();
    await add('Finish');
    expect(cards()).toHaveLength(5);
    await userEvent.click(screen.getByRole('button', { name: 'Undo' }));
    expect(cards()).toHaveLength(4);
    await userEvent.click(screen.getByRole('button', { name: 'Redo' }));
    expect(cards()).toHaveLength(5);
    await userEvent.click(screen.getByRole('button', { name: 'Tidy up' }));
    expect(getComputedStyle(card('Later').parentElement!).top).toBe('210px');
    await userEvent.click(screen.getByRole('button', { name: 'Discard' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await gone();
    expect(cards()).toHaveLength(5);
    await userEvent.click(screen.getByRole('button', { name: 'Discard' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Undo everything' }));
    await gone();
    expect(cards()).toHaveLength(4);
  });

  it('works from the keyboard', async () => {
    const { api, line } = show();
    const area = card('Tell sales');
    const key = (k: string, ctrlKey = false, shiftKey = false) => fireEvent.keyDown(screen.getByRole('toolbar'), { key: k, ctrlKey, shiftKey });
    expect(key('Delete')).toBe(true);
    expect(key('d', true)).toBe(true);
    await userEvent.click(area);
    expect(key('q')).toBe(true);
    key('d', true);
    expect(cards()).toHaveLength(4);
    key('Delete');
    expect(cards()).toHaveLength(3);
    key('z', true);
    expect(cards()).toHaveLength(4);
    key('Z', true, true);
    expect(cards()).toHaveLength(3);
    key('z', true);
    key('y', true);
    expect(cards()).toHaveLength(3);
    fireEvent.click(line('ask.yes>mail')!);
    key('Backspace');
    expect(line('ask.yes>mail')).not.toBeInTheDocument();
    // While typing the keys belong to the field, but Ctrl + S still saves.
    await userEvent.click(card('Tell sales'));
    const name = screen.getByLabelText('Name of the step');
    expect(fireEvent.keyDown(name, { key: 'z', metaKey: true })).toBe(true);
    expect(fireEvent.keyDown(name, { key: 's', ctrlKey: true })).toBe(false);
    await waitFor(() => expect(api.to(SAVE)).toHaveLength(1));
  });

  it('connects and moves on the drawing, and says why something cannot be', async () => {
    const { line } = show();
    const link = async (exit: string, to: string) => {
      await userEvent.click(screen.getByRole('button', { name: exit }));
      await userEvent.click(card(to));
    };
    await link('Connect "No" of Is it urgent?', 'Tell sales');
    expect(line('ask.no>mail')).toBeInTheDocument();
    await link('Connect "next" of Tell sales', 'Is it urgent?');
    expect(screen.getByText(/would make a circle/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText(/would make a circle/)).not.toBeInTheDocument();
    fireEvent.click(line('ask.no>mail')!);
    await userEvent.click(screen.getByRole('button', { name: 'Remove the connection' }));
    expect(line('ask.no>mail')).not.toBeInTheDocument();
    fireEvent.keyDown(card('Tell sales'), { key: 'ArrowUp' });
    expect(getComputedStyle(card('Tell sales').parentElement!).top).toBe('70px');
  });

  it('puts a step into the picked connection', async () => {
    const { line } = show();
    fireEvent.click(line('ask.yes>mail')!);
    await add('Wait');
    expect(line('delay_3.next>mail')).toBeInTheDocument();
  });

  it('leads a step on without the mouse, copies and removes it', async () => {
    const d = drawing({ edges: [...drawing().edges, { from: 'ask', exit: 'old', to: 'mail' }], nodes: [...drawing().nodes, step('end', 'finish')] });
    const { line } = show(flow({ drawing: d }));
    await userEvent.click(card('Is it urgent?'));
    expect(screen.getByText('old (gone)')).toBeInTheDocument();
    await pick('Lead "No" to', 'Tell sales');
    expect(line('ask.no>mail')).toBeInTheDocument();
    await userEvent.click(screen.getAllByTestId('CancelIcon')[0]);
    expect(line('ask.yes>mail')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Copy step' }));
    expect(cards()).toHaveLength(5);
    await userEvent.click(screen.getByRole('button', { name: 'Remove' }));
    expect(cards()).toHaveLength(4);
    await userEvent.click(card('Finish'));
    expect(screen.getByText('The run ends here.')).toBeInTheDocument();
  });

  it('changes what is around the steps', async () => {
    const { api } = show();
    await pick('By hand', 'Nobody runs it by hand');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(sent(api).starts.byHand).toBe('nobody'));
  });

  it('shows problems at their step, and how many are elsewhere', async () => {
    show(flow({ issues: [
      { node: '', level: 'warning', message: 'Nothing starts it.' }, { node: 'mail', level: 'error', message: 'Say what to send.' },
      { node: 'ask', level: 'warning', message: 'One choice only.' },
    ] }));
    expect(screen.getByText('Nothing starts it.')).toBeInTheDocument();
    expect(screen.getByText('2 more to look at elsewhere.')).toBeInTheDocument();
    await userEvent.click(card('Tell sales Say what to send.'));
    expect(screen.getAllByText('Say what to send.')).toHaveLength(2);
    await userEvent.click(screen.getByRole('button', { name: 'Tidy up' }));
    expect(screen.getByText('2 more to look at elsewhere. Save to check again.')).toBeInTheDocument();
  });

  it('shows the figures of the last month on the steps', async () => {
    const { api } = show(flow(), { [`GET ${API}/flows/w1/figures`]: figures() });
    await userEvent.click(screen.getByRole('button', { name: 'Show figures' }));
    expect(await screen.findByRole('button', { name: 'Tell sales 9 times, 2 failed' })).toBeInTheDocument();
    expect(card('Is it urgent? 12 times, 0 failed')).toBeInTheDocument();
    expect(api.calls[0].query.get('days')).toBe('30');
    await userEvent.click(screen.getByRole('button', { name: 'Hide figures' }));
    expect(card('Tell sales')).toBeInTheDocument();
  });

  it('redraws with AI, which can be undone', async () => {
    const path = `POST ${API}/flow-drafts`;
    const drawn = drawing({ nodes: [...drawing().nodes, step('boss', 'notify', { title: 'Tell the owner' })] });
    const { api } = show(flow(), { [path]: { name: 'x', description: '', drawing: drawn, issues: [{ node: 'boss', level: 'error', message: 'Say who.' }] } });
    await userEvent.click(screen.getByRole('button', { name: 'Change with AI' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await gone();
    await userEvent.click(screen.getByRole('button', { name: 'Change with AI' }));
    fill('What should change', 'Also tell the owner');
    await userEvent.click(screen.getByRole('button', { name: 'Draw' }));
    expect(await screen.findByRole('button', { name: 'Tell the owner Say who.' })).toBeInTheDocument();
    expect(api.to(path)[0].body).toMatchObject({ request: 'Also tell the owner', drawing: { nodes: [{ id: 'start' }, {}, {}] } });
    await gone();
    await userEvent.click(screen.getByRole('button', { name: 'Undo' }));
    expect(cards()).toHaveLength(3);
  });

  it('can only be looked at by others', async () => {
    show(flow({ may: { edit: false, manage: false, run: true } }));
    expect(screen.getByText(/Only its owner/)).toBeInTheDocument();
    await userEvent.click(card('Is it urgent?'));
    expect(screen.queryByRole('button', { name: 'Remove' })).not.toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: 'Lead "No" to' })).not.toBeInTheDocument();
    fireEvent.keyDown(card('Is it urgent?'), { key: 'Delete' });
    expect(cards()).toHaveLength(3);
  });
});
