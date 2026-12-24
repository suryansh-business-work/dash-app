/** The shared flow editor with the steps of a bot. */
import { FlowEditor, type FlowGraph, type FlowIssue } from '@dashapp/platform-ui';
import { useState } from 'react';
import { exitsOf, Inspector, KINDS, summaryOf, variablesOf } from './flowKinds.tsx';

type Props = Readonly<{ graph: FlowGraph; issues: FlowIssue[]; onChange: (graph: FlowGraph) => void; readOnly: boolean }>;

export function Canvas({ graph, issues, onChange, readOnly }: Props) {
  const [selected, setSelected] = useState<string | null>(null);
  const variables = variablesOf(graph.nodes);
  return (
    <FlowEditor
      graph={graph} kinds={KINDS} exitsOf={exitsOf} summaryOf={summaryOf} issues={issues} readOnly={readOnly}
      selected={selected} onSelect={setSelected} onChange={readOnly ? undefined : onChange}
      inspector={(node, update) => <Inspector node={node} variables={variables} update={update} readOnly={readOnly} />}
    />
  );
}
