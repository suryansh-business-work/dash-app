/** The steps of a call workflow on a canvas: added from a palette, dragged about, joined by arrows that say when to take them. */
import { FlowEditor, type FlowExit, type FlowGraph, type FlowIssue, type FlowNode } from '@dashapp/platform-ui';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import { useMemo, useState } from 'react';
import { ACTIONS, blankStep, SOURCES, STEP_KINDS, type Step } from '../leads/detail/callingApi.ts';

const KINDS = STEP_KINDS.map(({ value, label }) => ({ kind: value, label, single: value === 'start' }));
const ROW = 104;

const stepOf = (node: FlowNode) => node.config as unknown as Step;
/** One exit for every branch, and one more to add another. */
const exitsOf = (node: FlowNode): FlowExit[] => {
  if (node.kind === 'end') return [];
  const { next } = stepOf(node);
  return [...next.map((b, i) => ({ id: String(i), label: b.when || 'always' })), { id: String(next.length), label: next.length ? 'another way' : 'next' }];
};
const named = (list: ReadonlyArray<{ value: string; label: string }>, value: string) => list.find((x) => x.value === value)?.label ?? '';
const summaryOf = (node: FlowNode) => {
  const s = stepOf(node);
  return s.text || named(SOURCES, s.source) || [named(ACTIONS, s.action), s.stage].filter(Boolean).join(': ') || s.id;
};

/** Steps saved before there was a canvas stand below each other. */
export function toGraph(steps: Step[]): FlowGraph {
  const placed = steps.some((s) => s.x || s.y);
  return {
    nodes: steps.map((s, i) => ({ id: s.id, kind: s.kind, x: placed ? s.x ?? 0 : 20, y: placed ? s.y ?? 0 : 20 + i * ROW, config: s as unknown as Record<string, unknown> })),
    edges: steps.flatMap((s) => s.next.map((b, i) => ({ from: s.id, exit: String(i), to: b.to }))),
  };
}

export function toSteps({ nodes, edges }: FlowGraph): Step[] {
  const steps = nodes.map((n): Step => {
    const s: Step = { ...blankStep(0), ...stepOf(n) };
    const ways = edges.filter((e) => e.from === n.id).sort((a, b) => Number(a.exit) - Number(b.exit));
    return { ...s, id: n.id, kind: n.kind, x: n.x, y: n.y, next: ways.map((e) => ({ to: e.to, when: s.next[Number(e.exit)]?.when ?? '' })) };
  });
  // The conversation begins with its first step.
  return [...steps.filter((s) => s.kind === 'start'), ...steps.filter((s) => s.kind !== 'start')];
}

type Wrong = { message?: unknown; [key: string]: unknown };
/** The messages of a form's errors, whatever they are nested in. */
const messagesOf = (wrong: unknown): string[] => {
  if (!wrong || typeof wrong !== 'object') return [];
  const { message, ref: _ref, type: _type, ...rest } = wrong as Wrong;
  return [...(typeof message === 'string' && message ? [message] : []), ...Object.values(rest).flatMap(messagesOf)];
};
export const issuesOf = (steps: Step[], wrong: unknown): FlowIssue[] => (Array.isArray(wrong)
  ? steps.flatMap((s, i) => messagesOf(wrong[i]).map((message) => ({ node: s.id, message })))
  : messagesOf(wrong).map((message) => ({ node: null, message })));

/** The settings of the picked step. */
function Settings({ step, onChange }: Readonly<{ step: Step; onChange: (step: Step) => void }>) {
  const set = (part: Partial<Step>) => onChange({ ...step, ...part });
  const pick = (label: string, value: string, list: ReadonlyArray<{ value: string; label: string }>, field: 'source' | 'action') => (
    <TextField select size="small" label={label} value={value} onChange={(e) => set({ [field]: e.target.value })}>
      {list.map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
    </TextField>
  );
  return (
    <>
      {step.kind !== 'start' && <TextField size="small" label="What the AI says, asks or checks" multiline minRows={2} value={step.text} onChange={(e) => set({ text: e.target.value })} />}
      {step.kind === 'data' && pick('Data to read', step.source, SOURCES, 'source')}
      {step.kind === 'action' && pick('Action', step.action, ACTIONS, 'action')}
      {step.action === 'set_lead_stage' && <TextField size="small" label="Stage" value={step.stage} onChange={(e) => set({ stage: e.target.value })} />}
      {step.next.map((b, i) => (
        <TextField
          key={`${b.to}-${String(i)}`} size="small" label={`When it goes to ${b.to}`} helperText="Empty: always." value={b.when}
          onChange={(e) => set({ next: step.next.map((x, at) => (at === i ? { ...x, when: e.target.value } : x)) })}
        />
      ))}
    </>
  );
}

export function WorkflowCanvas({ steps, errors, onChange }: Readonly<{ steps: Step[]; errors: unknown; onChange: (steps: Step[]) => void }>) {
  const [selected, setSelected] = useState<string | null>(null);
  const graph = useMemo(() => toGraph(steps), [steps]);
  const change = (g: FlowGraph) => onChange(toSteps({ ...g, nodes: g.nodes.map((n) => ({ ...n, config: { ...blankStep(0), ...n.config } })) }));
  return (
    <FlowEditor
      graph={graph} kinds={KINDS} exitsOf={exitsOf} summaryOf={summaryOf} issues={issuesOf(steps, errors)}
      selected={selected} onSelect={setSelected} onChange={change}
      inspector={(node, update) => <Settings step={stepOf(node)} onChange={(s) => update(s as unknown as Record<string, unknown>)} />}
    />
  );
}
