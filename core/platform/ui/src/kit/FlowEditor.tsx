import Add from '@mui/icons-material/Add';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState, type DragEvent, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import { t, tn } from '../i18n/texts.ts';
import { hiddenText, tokens } from '../theme.ts';
import { FlowMap, FlowView, fitZoom } from './FlowView.tsx';
import { ScrollBox } from './ScrollBox.tsx';

/** One step of a flow, placed on the canvas at `x`, `y`. `config` is whatever the step kind needs. */
export type FlowNode = { id: string; kind: string; x: number; y: number; config?: Record<string, unknown> };
/** An arrow: leaving step `from` through its exit `exit` and leading to step `to`. */
export type FlowEdge = { from: string; exit: string; to: string };
export type FlowGraph = { nodes: FlowNode[]; edges: FlowEdge[] };
/** A kind of step the palette offers. `single`: a flow has at most one (a trigger). */
export type FlowKind = { kind: string; label: string; description?: string; single?: boolean };
export type FlowExit = { id: string; label: string };
/** A problem with the flow; `node` is the step it is about, null for the flow as a whole. */
export type FlowIssue = { node: string | null; message: string };

export const FLOW_NODE_WIDTH = 190;
export const FLOW_NODE_HEIGHT = 64;
const GAP_Y = 40;
const GRID = 10;
/** A flow of this many steps gets a small map. */
const MAPPED = 6;
/** What a palette button carries while it is dragged onto the canvas. */
const STEP = 'application/x-flow-step';

const snap = (n: number) => Math.max(0, Math.round(n / GRID) * GRID);

/** A new step of `kind` below the lowest one (or under `near`), with an id not used yet. */
export function addFlowNode(graph: FlowGraph, kind: string, near?: string | null): { graph: FlowGraph; id: string } {
  const used = new Set(graph.nodes.map((n) => n.id));
  let i = graph.nodes.length + 1;
  while (used.has(`${kind}-${i}`)) i += 1;
  const id = `${kind}-${i}`;
  const anchor = graph.nodes.find((n) => n.id === near);
  const lowest = graph.nodes.reduce((max, n) => Math.max(max, n.y + FLOW_NODE_HEIGHT + GAP_Y), 0);
  const node: FlowNode = { id, kind, x: anchor ? anchor.x : 20, y: anchor ? anchor.y + FLOW_NODE_HEIGHT + GAP_Y : lowest || 20, config: {} };
  return { graph: { ...graph, nodes: [...graph.nodes, node] }, id };
}

/** Connect `from`'s `exit` to `to`, replacing what it led to; `to` null removes the arrow. */
export function connectFlow(graph: FlowGraph, from: string, exit: string, to: string | null): FlowGraph {
  const edges = graph.edges.filter((e) => !(e.from === from && e.exit === exit));
  return { ...graph, edges: to && to !== from ? [...edges, { from, exit, to }] : edges };
}

/** Remove a step and every arrow into or out of it. */
export function removeFlowNode(graph: FlowGraph, id: string): FlowGraph {
  return { nodes: graph.nodes.filter((n) => n.id !== id), edges: graph.edges.filter((e) => e.from !== id && e.to !== id) };
}

/** Move a step to `x`, `y` (snapped to the grid, never off the canvas). */
export function moveFlowNode(graph: FlowGraph, id: string, x: number, y: number): FlowGraph {
  return { ...graph, nodes: graph.nodes.map((n) => (n.id === id ? { ...n, x: snap(x), y: snap(y) } : n)) };
}

/** Replace a step's settings. */
export function configureFlowNode(graph: FlowGraph, id: string, config: Record<string, unknown>): FlowGraph {
  return { ...graph, nodes: graph.nodes.map((n) => (n.id === id ? { ...n, config } : n)) };
}

type Props = Readonly<{
  graph: FlowGraph;
  kinds: readonly FlowKind[];
  /** The exits of a step, in order. A step with none ends the flow. */
  exitsOf: (node: FlowNode) => FlowExit[];
  onChange?: (graph: FlowGraph) => void;
  selected?: string | null;
  onSelect?: (id: string | null) => void;
  /** One line on a step's card under its kind (what it sends, what it checks). */
  summaryOf?: (node: FlowNode) => string;
  /** The settings form of the selected step; `update` replaces its config. */
  inspector?: (node: FlowNode, update: (config: Record<string, unknown>) => void) => ReactNode;
  issues?: readonly FlowIssue[];
  /** Read only: no palette, no dragging, no editing. */
  readOnly?: boolean;
}>;

/**
 * A flow builder: steps on a canvas joined by arrows. Add steps from the palette, drag a card (or select it and use
 * the arrow keys) to move it, pick where each exit leads in the panel beside the canvas, and fill in the step's
 * settings there. A palette button can also be dragged to a place on the canvas. The view zooms, fits the whole flow and
 * goes full screen; a larger flow gets a small map. The flow itself is the caller's: every change comes back through `onChange`.
 */
export function FlowEditor({ graph, kinds, exitsOf, onChange, selected = null, onSelect, summaryOf, inspector, issues = [], readOnly = false }: Props) {
  const [drag, setDrag] = useState<{ id: string; dx: number; dy: number } | null>(null);
  const [zoom, setZoom] = useState(1);
  const [full, setFull] = useState(false);
  const canvas = useRef<HTMLDivElement>(null);
  const editable = !readOnly && !!onChange;
  const kindOf = (kind: string) => kinds.find((k) => k.kind === kind);
  const label = (node: FlowNode) => kindOf(node.kind)?.label ?? node.kind;
  const nodeIssues = (id: string) => issues.filter((i) => i.node === id);
  const general = issues.filter((i) => i.node === null || !graph.nodes.some((n) => n.id === i.node));
  const current = graph.nodes.find((n) => n.id === selected) ?? null;
  const width = Math.max(640, ...graph.nodes.map((n) => n.x + FLOW_NODE_WIDTH + 40));
  const height = Math.max(320, ...graph.nodes.map((n) => n.y + FLOW_NODE_HEIGHT + 40));

  // The palette (the only caller) shows only while editable, so onChange is set.
  const add = (kind: string) => {
    const next = addFlowNode(graph, kind, selected);
    onChange!(next.graph);
    onSelect?.(next.id);
  };

  useEffect(() => {
    if (!full) return undefined;
    const leave = (e: globalThis.KeyboardEvent) => { if (e.key === 'Escape' && !e.defaultPrevented) setFull(false); };
    window.addEventListener('keydown', leave);
    return () => window.removeEventListener('keydown', leave);
  }, [full]);

  /** The place under the pointer in the canvas's own pixels, whatever the zoom. */
  const placeOf = (event: { clientX: number; clientY: number }) => {
    const box = canvas.current!.getBoundingClientRect();
    return { x: (event.clientX - box.left) / zoom, y: (event.clientY - box.top) / zoom };
  };
  const drop = (event: DragEvent) => {
    const kind = event.dataTransfer.getData(STEP);
    if (!editable || !kinds.some((k) => k.kind === kind)) return;
    event.preventDefault();
    const { x, y } = placeOf(event);
    const next = addFlowNode(graph, kind);
    onChange(moveFlowNode(next.graph, next.id, x - FLOW_NODE_WIDTH / 2, y - FLOW_NODE_HEIGHT / 2));
    onSelect?.(next.id);
  };

  const pointerDown = (event: PointerEvent, node: FlowNode) => {
    onSelect?.(node.id);
    if (!editable) return;
    const { x, y } = placeOf(event);
    setDrag({ id: node.id, dx: x - node.x, dy: y - node.y });
  };
  const pointerMove = (event: PointerEvent) => {
    // A drag starts only while editable (onChange set), on a card inside the canvas.
    if (!drag) return;
    const { x, y } = placeOf(event);
    onChange!(moveFlowNode(graph, drag.id, x - drag.dx, y - drag.dy));
  };
  const keyDown = (event: KeyboardEvent, node: FlowNode) => {
    const step: Record<string, [number, number]> = { ArrowLeft: [-GRID, 0], ArrowRight: [GRID, 0], ArrowUp: [0, -GRID], ArrowDown: [0, GRID] };
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      onSelect?.(node.id);
    } else if (editable && step[event.key]) {
      event.preventDefault();
      const [dx, dy] = step[event.key]!;
      onChange!(moveFlowNode(graph, node.id, node.x + dx, node.y + dy));
    } else if (editable && event.key === 'Delete') {
      onChange!(removeFlowNode(graph, node.id));
      onSelect?.(null);
    }
  };

  const arrows = graph.edges.flatMap((e) => {
    const a = graph.nodes.find((n) => n.id === e.from);
    const b = graph.nodes.find((n) => n.id === e.to);
    if (!a || !b) return [];
    const exits = exitsOf(a);
    const index = Math.max(0, exits.findIndex((x) => x.id === e.exit));
    const x1 = a.x + (FLOW_NODE_WIDTH * (index + 1)) / (exits.length + 1);
    const y1 = a.y + FLOW_NODE_HEIGHT;
    const x2 = b.x + FLOW_NODE_WIDTH / 2;
    const y2 = b.y;
    const name = exits.find((x) => x.id === e.exit)?.label ?? e.exit;
    return [{ key: `${e.from}:${e.exit}`, x1, y1, x2, y2, name: exits.length > 1 ? name : '' }];
  });

  return (
    <Stack spacing={1.5} sx={full ? { position: 'fixed', inset: 0, zIndex: 'appBar', bgcolor: 'background.default', p: 2, overflow: 'auto' } : undefined}>
      <FlowView zoom={zoom} onZoom={setZoom} full={full} onFull={setFull} onFit={() => setZoom(fitZoom(canvas.current!.parentElement!, width, height))} />
      {editable && (
        <Stack direction="row" role="toolbar" aria-label={t('Add a step')} sx={{ flexWrap: 'wrap', gap: 1 }}>
          {kinds.map((k) => {
            const taken = k.single && graph.nodes.some((n) => n.kind === k.kind);
            return (
              <Button key={k.kind} size="small" variant="outlined" color="inherit" startIcon={<Add />} disabled={taken} title={k.description} onClick={() => add(k.kind)}
                draggable={!taken} onDragStart={(event) => event.dataTransfer.setData(STEP, k.kind)}>
                {k.label}
              </Button>
            );
          })}
        </Stack>
      )}
      {general.length > 0 && (
        <Alert severity="warning">
          {general.map((i) => <div key={i.message}>{i.message}</div>)}
        </Alert>
      )}
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'minmax(0, 1fr) 320px' }, gap: 1.5, alignItems: 'start' }}>
        <Box sx={{ position: 'relative' }}>
          <ScrollBox label={t('Flow canvas')} sx={{ overflow: 'auto', border: 1, borderColor: 'divider', borderRadius: 1, bgcolor: tokens.raised, ...(full ? { height: 'calc(100vh - 190px)' } : { maxHeight: 640 }) }}>
            <Box
              ref={canvas}
              role="application"
              aria-label={t('Flow canvas')}
              onPointerMove={pointerMove}
              onPointerUp={() => setDrag(null)}
              onPointerLeave={() => setDrag(null)}
              onDragOver={(event) => { if (editable) event.preventDefault(); }}
              onDrop={drop}
              onClick={(event) => { if (event.target === event.currentTarget) onSelect?.(null); }}
              sx={{ position: 'relative', width, height, zoom, backgroundImage: `radial-gradient(color-mix(in srgb, ${tokens.textSecondary} 14%, transparent) 1px, transparent 1px)`, backgroundSize: `${GRID * 2}px ${GRID * 2}px` }}
            >
              {graph.nodes.length === 0 && (
                <Typography variant="body2" color="text.secondary" sx={{ p: 2 }}>
                  {editable ? t('Add a first step from the buttons above.') : t('This flow has no steps yet.')}
                </Typography>
              )}
              <svg width={width} height={height} style={{ position: 'absolute', inset: 0, pointerEvents: 'none' }} aria-hidden="true">
                <defs>
                  <marker id="flow-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
                    <path d="M 0 0 L 10 5 L 0 10 z" style={{ fill: tokens.textSecondary }} />
                  </marker>
                </defs>
                {arrows.map((a) => {
                  const mid = (a.y1 + a.y2) / 2;
                  return (
                    <g key={a.key}>
                      <path d={`M ${a.x1} ${a.y1} C ${a.x1} ${mid}, ${a.x2} ${mid}, ${a.x2} ${a.y2}`} fill="none" style={{ stroke: tokens.textSecondary }} strokeWidth={1.5} markerEnd="url(#flow-arrow)" />
                      {a.name && <text x={(a.x1 + a.x2) / 2 + 4} y={mid} fontSize={13} style={{ fill: tokens.textSecondary }}>{a.name}</text>}
                    </g>
                  );
                })}
              </svg>
              {graph.nodes.map((node) => {
                const problems = nodeIssues(node.id);
                const isSelected = node.id === selected;
                const title = summaryOf?.(node) || node.id;
                return (
                  <Paper
                    key={node.id}
                    variant="outlined"
                    role="button"
                    tabIndex={0}
                    aria-pressed={isSelected}
                    onPointerDown={(event) => pointerDown(event, node)}
                    onKeyDown={(event) => keyDown(event, node)}
                    sx={{
                      position: 'absolute', left: node.x, top: node.y, width: FLOW_NODE_WIDTH, height: FLOW_NODE_HEIGHT, px: 1.25, py: 0.75,
                      cursor: editable ? 'grab' : 'pointer', touchAction: 'none', userSelect: 'none', overflow: 'hidden',
                      borderWidth: isSelected ? 2 : 1,
                      borderColor: problems.length ? tokens.error : isSelected ? tokens.accent : 'divider',
                    }}
                  >
                    <Typography variant="caption" color="text.secondary" component="div" noWrap>{label(node)}</Typography>
                    <Typography variant="body2" sx={{ fontWeight: 600 }} noWrap>
                      {title}
                      {problems.length > 0 && <Box component="span" sx={hiddenText}>{tn(problems.length, '{{count}} problem', '{{count}} problems')}</Box>}
                    </Typography>
                  </Paper>
                );
              })}
            </Box>
          </ScrollBox>
          {graph.nodes.length >= MAPPED && <FlowMap canvas={canvas} nodes={graph.nodes} width={width} height={height} zoom={zoom} selected={selected} />}
        </Box>
        <Paper variant="outlined" sx={{ p: 1.5 }} aria-label={t('Step settings')} role="region">
          {!current ? (
            <Typography variant="body2" color="text.secondary">{t('Select a step to see its settings and where it leads.')}</Typography>
          ) : (
            <Stack spacing={1.5}>
              <Box>
                <Typography variant="h2" component="h2">{label(current)}</Typography>
                {kindOf(current.kind)?.description && <Typography variant="caption" color="text.secondary">{kindOf(current.kind)?.description}</Typography>}
              </Box>
              {nodeIssues(current.id).map((i) => <Alert key={i.message} severity="warning">{i.message}</Alert>)}
              {inspector?.(current, (config) => onChange?.(configureFlowNode(graph, current.id, config)))}
              {exitsOf(current).length === 0 ? (
                <Typography variant="caption" color="text.secondary">{t('The flow ends here.')}</Typography>
              ) : (
                exitsOf(current).map((exit) => {
                  const to = graph.edges.find((e) => e.from === current.id && e.exit === exit.id)?.to ?? '';
                  return (
                    <TextField
                      key={exit.id}
                      select
                      size="small"
                      label={exitsOf(current).length > 1 ? t('Then ({{exit}})', { exit: exit.label }) : t('Then')}
                      value={graph.nodes.some((n) => n.id === to) ? to : ''}
                      disabled={!editable}
                      onChange={(event) => onChange?.(connectFlow(graph, current.id, exit.id, event.target.value || null))}
                    >
                      <MenuItem value="">{t('End the flow')}</MenuItem>
                      {graph.nodes.filter((n) => n.id !== current.id && kindOf(n.kind)?.single !== true).map((n) => (
                        <MenuItem key={n.id} value={n.id}>{`${label(n)} · ${summaryOf?.(n) || n.id}`}</MenuItem>
                      ))}
                    </TextField>
                  );
                })
              )}
              {editable && (
                <Button color="error" size="small" sx={{ alignSelf: 'flex-start' }} onClick={() => { onChange!(removeFlowNode(graph, current.id)); onSelect?.(null); }}>
                  {t('Delete step')}
                </Button>
              )}
            </Stack>
          )}
        </Paper>
      </Box>
    </Stack>
  );
}
