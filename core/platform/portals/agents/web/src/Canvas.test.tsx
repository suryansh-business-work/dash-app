import type { FlowGraph, FlowNode } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import { Canvas } from './Canvas.tsx';
import { graph } from './fixtures.tsx';
import { exitsOf, Inspector, KINDS, stepName, summaryOf, variablesOf } from './flowKinds.tsx';

const node = (kind: string, config?: Record<string, unknown>): FlowNode => ({ id: 'a', kind, x: 0, y: 0, config });
const exits = (kind: string, config?: Record<string, unknown>) => exitsOf(node(kind, config)).map((e) => e.id);

describe('steps', () => {
  it('have the exits the server knows', () => {
    expect(exits('buttons', { options: 'Yes\n\nNo | never' })).toEqual(['option:0', 'option:1', 'other', 'timeout']);
    expect(exitsOf(node('list', { options: 'Tea | Assam' }))[0]).toEqual({ id: 'option:0', label: 'Tea' });
    expect(exits('question')).toEqual(['next', 'other', 'timeout']);
    expect(exits('keywords', { routes: 'price, cost\nopen' })).toEqual(['route:0', 'route:1', 'other']);
    expect(exits('ai_sort', { labels: 'a\nb' })).toEqual(['label:0', 'label:1', 'other']);
    expect(exits('ai_answer')).toEqual(['next', 'failed']);
    expect(exits('condition')).toEqual(['yes', 'no']);
    expect(exits('handover')).toEqual([]);
    expect(exits('message')).toEqual(['next']);
  });

  it('say on their card what they do', () => {
    const said: Array<[string, Record<string, unknown> | undefined, string]> = [
      ['trigger', undefined, 'A message starts the bot'], ['question', { text: 'Name?' }, 'Name?'], ['media', { url: 'https://x.test/a' }, 'https://x.test/a'],
      ['media', { caption: 'Menu', url: 'u' }, 'Menu'], ['template', { template: 'hello' }, 'hello'], ['keywords', { routes: 'a\nb' }, 'a / b'], ['ai_sort', { labels: 'x\ny' }, 'x / y'],
      ['condition', { variable: 'name', operator: 'is_empty' }, 'name is empty'], ['set_variable', { name: 'n' }, 'n'], ['delay', { amount: 2, unit: 'hours' }, '2 hours'],
      ['ai_answer', { instruction: 'Help' }, 'Help'], ['tag', { tag: 'vip' }, 'vip'], ['handover', { text: 'Bye' }, 'Bye'], ['handover', { note: 'Order', text: 'Bye' }, 'Order'], ['end', undefined, ''],
    ];
    for (const [kind, config, text] of said) expect(summaryOf(node(kind, config))).toBe(text);
    expect(stepName('tag')).toBe('Tag');
    expect(stepName('gone')).toBe('gone');
  });

  it('list the names later steps can use', () => {
    expect(variablesOf([node('question', { saveAs: 'order' }), node('set_variable', { name: 'city' }), node('end')]).slice(-2)).toEqual(['order', 'city']);
  });

  it('have a form each, but the start and the end', async () => {
    mockApi({ 'GET /api/o/acme/templates': { items: [] } });
    const changes: unknown[] = [];
    for (const k of KINDS) {
      const { unmount, container } = renderPage(<Inspector node={node(k.kind)} variables={['message']} update={(c) => changes.push(c)} readOnly={false} />);
      if (k.kind === 'trigger' || k.kind === 'end') expect(container.querySelector('input, textarea')).toBeNull();
      else expect(screen.getByText('message')).toBeInTheDocument();
      unmount();
    }
    renderPage(<Inspector node={node('ai_answer', { instruction: 'Help' })} variables={[]} update={(c) => changes.push(c)} readOnly={false} />);
    await userEvent.click(screen.getByRole('switch', { name: 'Send the answer to the person' }));
    fireEvent.change(screen.getByLabelText('Keep the answer as'), { target: { value: 'reply' } });
    expect(changes).toEqual([{ instruction: 'Help', send: false }, { instruction: 'Help', saveAs: 'reply' }]);
    renderPage(<Inspector node={node('template', { template: 'x', more: 1 })} variables={[]} update={(c) => changes.push(c)} readOnly={false} />);
    fireEvent.change(screen.getByLabelText('Values of its parameters, one a line'), { target: { value: 'a' } });
    expect(changes.at(-1)).toEqual({ template: 'x', more: 1, params: 'a', url: '' });
  });
});

function Page({ readOnly = false, onGraph = () => {} }: Readonly<{ readOnly?: boolean; onGraph?: (g: FlowGraph) => void }>) {
  const [g, setG] = useState(graph);
  return <Canvas graph={g} issues={[{ node: 'menu', message: 'Two options are the same' }]} readOnly={readOnly} onChange={(next) => { setG(next); onGraph(next); }} />;
}

describe('the canvas', () => {
  it('zooms, drags by the zoom and goes full screen', async () => {
    let latest = graph;
    renderPage(<Page onGraph={(g) => { latest = g; }} />);
    for (let i = 0; i < 6; i += 1) await userEvent.click(screen.getByRole('button', { name: 'Zoom out' }));
    expect(screen.getByRole('button', { name: 'Zoom out' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Back to 100%' })).toHaveTextContent('40%');
    await userEvent.click(screen.getByRole('button', { name: 'Zoom in' }));
    const step = screen.getByRole('button', { name: /^Buttons .* 1 problem/ });
    fireEvent.pointerDown(step, { clientX: 100, clientY: 100 });
    fireEvent.pointerMove(screen.getByRole('application'), { clientX: 150, clientY: 100 });
    fireEvent.pointerUp(step);
    expect(latest.nodes[1]).toMatchObject({ x: 120, y: 140 });
    fireEvent.keyDown(step, { key: 'ArrowRight' });
    expect(latest.nodes[1]).toMatchObject({ x: 130, y: 140 });
    await userEvent.click(screen.getByRole('button', { name: 'Back to 100%' }));
    expect(screen.getByRole('button', { name: 'Back to 100%' })).toHaveTextContent('100%');

    await userEvent.click(screen.getByRole('button', { name: 'Full screen' }));
    fireEvent.keyDown(window, { key: 'a' });
    expect(screen.getByRole('button', { name: 'Leave full screen' })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.getByRole('button', { name: 'Full screen' })).toBeInTheDocument();
  });

  it('only shows the steps to who may not change them', () => {
    renderPage(<Page readOnly />);
    expect(screen.queryByRole('toolbar', { name: 'Add a step' })).toBeNull();
    fireEvent.pointerDown(screen.getByRole('button', { name: /^Buttons / }));
    expect(within(screen.getByRole('region', { name: 'Step settings' })).getByLabelText('Question')).toBeDisabled();
  });
});
