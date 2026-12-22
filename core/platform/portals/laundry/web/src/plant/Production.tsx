/** Production: what waits at each stage of the plant, what the machines must still run, orders that are late, and the queue of one stage. */
import { Card, Stat, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Chip from '@mui/material/Chip';
import { useState } from 'react';
import type { Load, Queue } from '../api.ts';
import { BranchFilter, Loaded, moment, Page, Rows, Side, useDesk, useLabels } from '../common.tsx';

function StageQueue({ stage, branch }: Readonly<{ stage: string; branch: string }>) {
  const { api, go } = useDesk('production');
  const named = useLabels('items', 'stage').label;
  const state = useApi<Queue>(api(`queue/${stage}`, { branch }));
  return (
    <Card title={`Waiting at ${named(stage)}`}>
      <Loaded state={state}>
        {(q) => (
          <Rows
            label={`Queue at ${named(stage)}`} empty="Nothing waits here." rows={q.items} id={(i) => i.id} onOpen={(i) => go(`?tag=${encodeURIComponent(i.tag)}`, 'scan')}
            columns={[
              { label: 'Tag', cell: (i) => i.tag },
              { label: 'Express', cell: (i) => (i.express ? <Chip size="small" color="warning" label="Express" /> : '') },
              { label: 'Weight', cell: (i) => `${i.weightKg} kg`, end: true },
            ]}
          />
        )}
      </Loaded>
    </Card>
  );
}

function Board({ load, branch }: Readonly<{ load: Load; branch: string }>) {
  const { go } = useDesk('production');
  const named = useLabels('items', 'stage').label;
  const [stage, setStage] = useState('');
  return (
    <>
      {load.overCapacity && <Alert severity="warning">More is due by tomorrow than the plant can do in two days.</Alert>}
      <Side columns={3}>
        <Stat label="Pieces due by tomorrow" value={load.dueByTomorrow} />
        <Stat label="Pieces a day" value={load.dailyCapacity} hint="What the branches can do" />
        <Stat label="Late orders" value={load.overdue.length} />
      </Side>
      <Side>
        <Card title="Waiting per stage">
          <Rows
            label="Waiting per stage" empty="Nothing is in work." rows={load.stages} id={(s) => s.stage} onOpen={(s) => setStage(s.stage)}
            columns={[
              { label: 'Stage', cell: (s) => named(s.stage) },
              { label: 'Pieces', cell: (s) => s.pieces, end: true },
              { label: 'Express', cell: (s) => s.express, end: true },
              { label: 'Weight', cell: (s) => `${s.kg} kg`, end: true },
            ]}
          />
        </Card>
        <Card title="Machines">
          <Rows
            label="Machines" empty="No machine stages." rows={load.machines} id={(m) => m.stage}
            columns={[
              { label: 'Stage', cell: (m) => named(m.stage) },
              { label: 'Waiting', cell: (m) => `${m.pieces} pieces, ${m.kg} kg` },
              { label: 'Working', cell: (m) => `${m.working} of ${m.machines}` },
              { label: 'Hours of work', cell: (m) => (m.hours === null ? 'No machine' : m.hours), end: true },
            ]}
          />
        </Card>
      </Side>
      {stage && <StageQueue stage={stage} branch={branch} />}
      <Card title="Late orders">
        <Rows
          label="Late orders" empty="No order is late." rows={load.overdue} id={(o) => o.id} onOpen={(o) => go(`/${o.id}`, 'orders')}
          columns={[{ label: 'Number', cell: (o) => o.number }, { label: 'Customer', cell: (o) => o.customer }, { label: 'Was due', cell: (o) => moment(o.dueAt) }]}
        />
      </Card>
    </>
  );
}

export function Production({ title }: Readonly<{ title: string }>) {
  const { api } = useDesk('production');
  const [branch, setBranch] = useState('');
  const state = useApi<Load>(api('load', { branch }));
  return (
    <Page title={title} description="Pieces in work at each stage. Open a stage to see its queue." actions={<BranchFilter value={branch} onChange={setBranch} />}>
      <Loaded state={state}>{(load) => <Board load={load} branch={branch} />}</Loaded>
    </Page>
  );
}
