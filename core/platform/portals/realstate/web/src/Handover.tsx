/** Handover: units past their agreement, what still stands before the keys (money, snags, possession) and who took them. */
import { useApi } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import type { Handover as Row } from './api.ts';
import { Choice, Line, Lines, Loaded, Page, Side, useDesk, useProject } from './common.tsx';

function Rows({ title, empty, rows }: Readonly<{ title: string; empty: string; rows: Row[] }>) {
  const desk = useDesk('handover');
  return (
    <Lines title={title} empty={empty}>
      {rows.map((r) => (
        <Line
          key={r.id} main={<Link component="button" onClick={() => desk.open('bookings', `/${r.id}`)}>{`${r.unit} · ${r.buyer}`}</Link>}
          detail={r.handedOverOn ? `Keys on ${r.handedOverOn}` : r.blockers.length > 0 ? r.blockers.join(' · ') : `Possession offered on ${r.possessionOn}`}
          end={<Choice module="bookings" value={r.status} />}
        />
      ))}
    </Lines>
  );
}

export function Handover({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('handover');
  const { project, picker } = useProject('handover', true);
  const state = useApi<{ rows: Row[] }>(desk.api('handover', { project }));
  return (
    <Page
      title={title} description="Keys go only when nothing is left to pay and every snag is closed."
      actions={<Stack direction="row" sx={{ gap: 1 }}>{picker}<Button onClick={() => desk.open('snags')}>Snags</Button></Stack>}
    >
      <Loaded state={state}>
        {({ rows }) => (
          <Side>
            <Rows title="Ready for the keys" empty="Nobody is ready yet." rows={rows.filter((r) => r.ready)} />
            <Rows title="Waiting" empty="Nothing waits." rows={rows.filter((r) => !r.ready && r.status !== 'handed-over')} />
            <Rows title="Handed over" empty="No keys handed over yet." rows={rows.filter((r) => r.status === 'handed-over')} />
          </Side>
        )}
      </Loaded>
    </Page>
  );
}
