import { createEvent, fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { renderPage } from '../testing.tsx';
import {
  addFlowNode, configureFlowNode, connectFlow, FlowEditor, moveFlowNode, removeFlowNode,
  type FlowExit, type FlowGraph, type FlowKind, type FlowNode,
} from './FlowEditor.tsx';
import { fitZoom } from './FlowView.tsx';

const kinds: FlowKind[] = [
  { kind: 'start', label: 'Start', single: true },
  { kind: 'send', label: 'Send', description: 'Sends a message' },
  { kind: 'check', label: 'Check' },
];
const exitsOf = (n: FlowNode): FlowExit[] =>
  n.kind === 'check' ? [{ id: 'yes', label: 'Yes' }, { id: 'no', label: 'No' }] : n.kind === 'stop' ? [] : [{ id: 'next', label: 'Next' }];

const graph: FlowGraph = {
  nodes: [
    { id: 's', kind: 'start', x: 20, y: 20 },
    { id: 'c', kind: 'check', x: 20, y: 140 },
    { id: 'm', kind: 'send', x: 20, y: 260, config: { text: 'Hello' } },
  ],
  edges: [{ from: 's', exit: 'next', to: 'c' }, { from: 'c', exit: 'yes', to: 'm' }],
};

describe('flow graph helpers', () => {
  it('adds steps with fresh ids below the rest or under the selected one', () => {
    const a = addFlowNode(graph, 'send');
    expect(a.id).toBe('send-4');
    expect(a.graph.nodes.at(-1)).toMatchObject({ x: 20, y: 364 });
    const b = addFlowNode(graph, 'send', 's');
    expect(b.graph.nodes.at(-1)).toMatchObject({ x: 20, y: 124 });
    expect(addFlowNode({ nodes: [], edges: [] }, 'start').graph.nodes[0]).toMatchObject({ id: 'start-1', y: 20 });
  });

  it('keeps one arrow per exit, never to itself, and drops arrows of removed steps', () => {
    expect(connectFlow(graph, 'c', 'yes', 's').edges).toContainEqual({ from: 'c', exit: 'yes', to: 's' });
    expect(connectFlow(graph, 'c', 'yes', 's').edges.filter((e) => e.from === 'c')).toHaveLength(1);
    expect(connectFlow(graph, 'c', 'yes', null).edges).toEqual([{ from: 's', exit: 'next', to: 'c' }]);
    expect(connectFlow(graph, 'c', 'no', 'c').edges).toHaveLength(2);
    expect(removeFlowNode(graph, 'c')).toEqual({ nodes: [graph.nodes[0], graph.nodes[2]], edges: [] });
  });

  it('snaps moves to the grid and keeps steps on the canvas', () => {
    expect(moveFlowNode(graph, 'm', 33, -15).nodes[2]).toMatchObject({ x: 30, y: 0 });
    expect(configureFlowNode(graph, 'm', { text: 'Hi' }).nodes[2]?.config).toEqual({ text: 'Hi' });
  });
});

function Harness({ onChange, start = graph }: Readonly<{ onChange?: (g: FlowGraph) => void; start?: FlowGraph }>) {
  const [g, setG] = useState(start);
  const [selected, setSelected] = useState<string | null>(null);
  return (
    <FlowEditor
      graph={g}
      kinds={kinds}
      exitsOf={exitsOf}
      selected={selected}
      onSelect={setSelected}
      summaryOf={(n) => (typeof n.config?.text === 'string' ? n.config.text : '')}
      issues={[{ node: 'c', message: 'Pick an operator' }, { node: null, message: 'The flow is not on yet' }]}
      inspector={(n, update) => (
        <input aria-label="Text" value={String(n.config?.text ?? '')} onChange={(e) => update({ ...n.config, text: e.target.value })} />
      )}
      onChange={(next) => { setG(next); onChange?.(next); }}
    />
  );
}

describe('FlowEditor', () => {
  it('shows the steps, their problems and the flow-wide ones', () => {
    renderPage(<Harness />);
    expect(screen.getByRole('button', { name: 'Check c 1 problem' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Send Hello' })).toBeInTheDocument();
    expect(screen.getByText('The flow is not on yet')).toBeInTheDocument();
    // A flow has one start: the palette offers no second one.
    expect(within(screen.getByRole('toolbar', { name: 'Add a step' })).getByRole('button', { name: 'Start' })).toBeDisabled();
  });

  it('adds a step from the palette and selects it', async () => {
    const onChange = vi.fn();
    renderPage(<Harness onChange={onChange} />);
    await userEvent.click(within(screen.getByRole('toolbar')).getByRole('button', { name: 'Send' }));
    expect(onChange.mock.lastCall?.[0].nodes).toHaveLength(4);
    expect(within(screen.getByRole('region', { name: 'Step settings' })).getByText('Sends a message')).toBeInTheDocument();
  });

  it('edits the selected step, its exits and deletes it', async () => {
    const onChange = vi.fn();
    renderPage(<Harness onChange={onChange} />);
    fireEvent.pointerDown(screen.getByRole('button', { name: 'Check c 1 problem' }));
    const panel = screen.getByRole('region', { name: 'Step settings' });
    expect(within(panel).getByText('Pick an operator')).toBeInTheDocument();
    await userEvent.click(within(panel).getByRole('combobox', { name: /Then \(No\)/ }));
    await userEvent.click(screen.getByRole('option', { name: 'Send · Hello' }));
    expect(onChange.mock.lastCall?.[0].edges).toContainEqual({ from: 'c', exit: 'no', to: 'm' });
    await userEvent.click(within(panel).getByRole('button', { name: 'Delete step' }));
    expect(onChange.mock.lastCall?.[0].nodes.map((n: FlowNode) => n.id)).toEqual(['s', 'm']);
    expect(screen.getByText('Select a step to see its settings and where it leads.')).toBeInTheDocument();
  });

  it('fills in settings through the inspector and moves steps with the keyboard', async () => {
    const onChange = vi.fn();
    renderPage(<Harness onChange={onChange} />);
    const card = screen.getByRole('button', { name: 'Send Hello' });
    card.focus();
    await userEvent.keyboard('{Enter}');
    await userEvent.type(screen.getByLabelText('Text'), '!');
    expect(onChange.mock.lastCall?.[0].nodes[2].config).toEqual({ text: 'Hello!' });
    screen.getByRole('button', { name: 'Send Hello!' }).focus();
    await userEvent.keyboard('{ArrowRight}');
    expect(onChange.mock.lastCall?.[0].nodes[2]).toMatchObject({ x: 30, y: 260 });
  });

  it('is read only without onChange', () => {
    renderPage(<FlowEditor graph={{ nodes: [], edges: [] }} kinds={kinds} exitsOf={exitsOf} />);
    expect(screen.queryByRole('toolbar')).not.toBeInTheDocument();
    expect(screen.getByText('This flow has no steps yet.')).toBeInTheDocument();
  });
});

describe('FlowEditor details', () => {
  it('skips ids already taken when adding', () => {
    const g: FlowGraph = { nodes: [{ id: 'send-2', kind: 'send', x: 0, y: 0 }], edges: [] };
    expect(addFlowNode(g, 'send').id).toBe('send-3');
  });

  it('drags a card on the canvas and stops on pointer up or leave', () => {
    const onChange = vi.fn();
    renderPage(<Harness onChange={onChange} />);
    const canvas = screen.getByRole('application', { name: 'Flow canvas' });
    // A move with no card held changes nothing.
    fireEvent.pointerMove(canvas, { clientX: 50, clientY: 50 });
    expect(onChange).not.toHaveBeenCalled();
    fireEvent.pointerDown(screen.getByRole('button', { name: 'Send Hello' }), { clientX: 30, clientY: 270 });
    fireEvent.pointerMove(canvas, { clientX: 110, clientY: 300 });
    expect(onChange.mock.lastCall?.[0].nodes[2]).toMatchObject({ x: 100, y: 290 });
    fireEvent.pointerUp(canvas);
    fireEvent.pointerMove(canvas, { clientX: 200, clientY: 300 });
    expect(onChange).toHaveBeenCalledTimes(1);
    fireEvent.pointerDown(screen.getByRole('button', { name: 'Send Hello' }), { clientX: 110, clientY: 300 });
    fireEvent.pointerLeave(canvas);
    fireEvent.pointerMove(canvas, { clientX: 200, clientY: 300 });
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it('picks the zoom that shows the whole flow, never above full size', () => {
    const box = { clientWidth: 600, clientHeight: 400 };
    expect(fitZoom(box, 1000, 400)).toBe(0.6);
    expect(fitZoom(box, 100, 100)).toBe(1);
    expect(fitZoom(box, 6000, 400)).toBe(0.4);
  });

  it('zooms, drags by the zoom, fits the flow and goes full screen', async () => {
    const onChange = vi.fn();
    renderPage(<Harness onChange={onChange} />);
    const view = within(screen.getByRole('group', { name: 'View' }));
    const canvas = screen.getByRole('application');
    for (let i = 0; i < 6; i += 1) await userEvent.click(view.getByRole('button', { name: 'Zoom out' }));
    expect(view.getByRole('button', { name: 'Zoom out' })).toBeDisabled();
    await userEvent.click(view.getByRole('button', { name: 'Zoom in' }));
    expect(view.getByRole('button', { name: 'Back to 100%' })).toHaveTextContent('50%');
    fireEvent.pointerDown(screen.getByRole('button', { name: 'Send Hello' }), { clientX: 100, clientY: 100 });
    fireEvent.pointerMove(canvas, { clientX: 150, clientY: 100 });
    fireEvent.pointerUp(canvas);
    expect(onChange.mock.lastCall?.[0].nodes[2]).toMatchObject({ x: 120, y: 260 });
    await userEvent.click(view.getByRole('button', { name: 'Back to 100%' }));
    expect(view.getByRole('button', { name: 'Back to 100%' })).toHaveTextContent('100%');
    vi.spyOn(canvas.parentElement!, 'clientWidth', 'get').mockReturnValue(480);
    vi.spyOn(canvas.parentElement!, 'clientHeight', 'get').mockReturnValue(600);
    await userEvent.click(view.getByRole('button', { name: 'Show the whole flow' }));
    expect(view.getByRole('button', { name: 'Back to 100%' })).toHaveTextContent('70%');
    await userEvent.click(view.getByRole('button', { name: 'Full screen' }));
    fireEvent.keyDown(window, { key: 'a' });
    expect(view.getByRole('button', { name: 'Leave full screen' })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(view.getByRole('button', { name: 'Full screen' })).toBeInTheDocument();
  });

  it('takes a step dragged from the palette where it is dropped', () => {
    const onChange = vi.fn();
    renderPage(<Harness onChange={onChange} />);
    const canvas = screen.getByRole('application');
    const kept: Record<string, string> = {};
    const dataTransfer = { setData: (k: string, v: string) => { kept[k] = v; }, getData: (k: string) => kept[k] ?? '' };
    expect(fireEvent.dragOver(canvas, { dataTransfer })).toBe(false);
    // Something else dropped on the canvas, such as a file, adds nothing.
    fireEvent.drop(canvas, { dataTransfer });
    expect(onChange).not.toHaveBeenCalled();
    fireEvent.dragStart(within(screen.getByRole('toolbar', { name: 'Add a step' })).getByRole('button', { name: 'Send' }), { dataTransfer });
    const event = createEvent.drop(canvas, { dataTransfer });
    Object.defineProperties(event, { clientX: { value: 400 }, clientY: { value: 232 } });
    fireEvent(canvas, event);
    expect(onChange.mock.lastCall?.[0].nodes.at(-1)).toMatchObject({ kind: 'send', x: 310, y: 200 });
  });

  it('gives a larger flow a map that goes where it is pressed', async () => {
    const nodes = Array.from({ length: 6 }, (_, i) => ({ id: `n${i}`, kind: 'send', x: 1000, y: i * 200 }));
    renderPage(<FlowEditor graph={{ nodes, edges: [] }} kinds={kinds} exitsOf={exitsOf} selected="n1" />);
    const box = screen.getByRole('application').parentElement!;
    fireEvent.pointerDown(screen.getByTestId('flow-map'), { clientX: 75, clientY: 30 });
    expect(box.scrollLeft).toBeCloseTo(615);
    expect(box.scrollTop).toBeCloseTo(246);
    fireEvent.scroll(box);
    expect(Number(screen.getByTestId('flow-map').lastElementChild!.getAttribute('x'))).toBeCloseTo(615);
    // Read only: nothing can be dropped.
    expect(fireEvent.dragOver(screen.getByRole('application'))).toBe(true);
  });

  it('deletes with the Delete key, ignores other keys, and clears the selection on a canvas click', () => {
    const onChange = vi.fn();
    renderPage(<Harness onChange={onChange} />);
    const card = screen.getByRole('button', { name: 'Send Hello' });
    fireEvent.keyDown(card, { key: ' ' });
    expect(screen.getByRole('region', { name: 'Step settings' })).toHaveTextContent('Sends a message');
    fireEvent.keyDown(card, { key: 'a' });
    expect(onChange).not.toHaveBeenCalled();
    // A click on a card is not a click on the canvas.
    fireEvent.click(card);
    expect(screen.getByRole('region', { name: 'Step settings' })).toHaveTextContent('Sends a message');
    fireEvent.click(screen.getByRole('application', { name: 'Flow canvas' }));
    expect(screen.getByText('Select a step to see its settings and where it leads.')).toBeInTheDocument();
    fireEvent.keyDown(card, { key: 'Delete' });
    expect(onChange.mock.lastCall?.[0].nodes.map((n: FlowNode) => n.id)).toEqual(['s', 'c']);
  });

  it('ends a flow, lets an exit end it, and asks for a first step when empty', async () => {
    const onChange = vi.fn();
    const start: FlowGraph = { nodes: [{ id: 'c', kind: 'check', x: 0, y: 0 }, { id: 'x', kind: 'stop', x: 0, y: 120 }], edges: [{ from: 'c', exit: 'yes', to: 'x' }] };
    renderPage(<Harness onChange={onChange} start={start} />);
    fireEvent.pointerDown(screen.getByRole('button', { name: /^stop x/ }));
    expect(screen.getByText('The flow ends here.')).toBeInTheDocument();
    fireEvent.pointerDown(screen.getByRole('button', { name: /^Check c/ }));
    await userEvent.click(screen.getByRole('combobox', { name: /Then \(Yes\)/ }));
    await userEvent.click(screen.getByRole('option', { name: 'End the flow' }));
    expect(onChange.mock.lastCall?.[0].edges).toEqual([]);
  });

  it('says to add a first step on an empty editable flow', () => {
    renderPage(<FlowEditor graph={{ nodes: [], edges: [] }} kinds={kinds} exitsOf={exitsOf} onChange={() => {}} />);
    expect(screen.getByText('Add a first step from the buttons above.')).toBeInTheDocument();
  });

  it('read only: selects but never moves, counts problems, and names unknown exits', () => {
    const onSelect = vi.fn();
    const g: FlowGraph = {
      nodes: [{ id: 'c', kind: 'check', x: 0, y: 0 }, { id: 'm', kind: 'send', x: 0, y: 120 }],
      edges: [{ from: 'c', exit: 'maybe', to: 'm' }, { from: 'c', exit: 'yes', to: 'gone' }],
    };
    const { container } = renderPage(
      <FlowEditor
        graph={g} kinds={kinds} exitsOf={exitsOf} readOnly onChange={() => {}} onSelect={onSelect} selected="c"
        issues={[{ node: 'c', message: 'One' }, { node: 'c', message: 'Two' }, { node: 'ghost', message: 'About a removed step' }]}
      />,
    );
    expect(screen.queryByRole('toolbar')).not.toBeInTheDocument();
    expect(screen.getByText('About a removed step')).toBeInTheDocument();
    const card = screen.getByRole('button', { name: 'Check c 2 problems' });
    fireEvent.pointerDown(card, { clientX: 5, clientY: 5 });
    expect(onSelect).toHaveBeenCalledWith('c');
    fireEvent.keyDown(card, { key: 'ArrowDown' });
    fireEvent.keyDown(card, { key: 'Delete' });
    expect(onSelect).toHaveBeenCalledTimes(1);
    // The arrow to a missing step is not drawn; the one through an unknown exit is labelled with its id.
    expect(container.querySelectorAll('svg g')).toHaveLength(1);
    expect(container.querySelector('svg text')).toHaveTextContent('maybe');
    expect(screen.getByRole('combobox', { name: /Then \(Yes\)/ })).toHaveAttribute('aria-disabled', 'true');
  });

  it('names a step of an unknown kind by its kind', () => {
    renderPage(<FlowEditor graph={{ nodes: [{ id: 'z', kind: 'mystery', x: 0, y: 0 }], edges: [] }} kinds={kinds} exitsOf={exitsOf} />);
    expect(screen.getByRole('button', { name: 'mystery z' })).toBeInTheDocument();
  });
});
