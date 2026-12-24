/** Where the notes of a meeting were sent by the standing rules, or will be: send one again, or stop one that still waits. */
import { StatusChip, useApi, usePolling, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ComponentProps } from 'react';
import { Loading, Problem, Rows, useAct, when } from './common.tsx';
import { changeDelivery, deliveriesPath, type Delivery, type MeetingDetail } from './notetakerApi.ts';

const CHANNELS: Record<string, string> = { email: 'Email', slack: 'Slack', whatsapp: 'WhatsApp' };
const STATUSES: Record<string, [string, ComponentProps<typeof StatusChip>['tone']]> = {
  waiting: ['Waiting', 'info'],
  sending: ['Sending', 'info'],
  sent: ['Sent', 'good'],
  delivered: ['Delivered', 'good'],
  read: ['Read', 'good'],
  failed: ['Not sent', 'bad'],
  skipped: ['Skipped', 'neutral'],
  cancelled: ['Cancelled', 'neutral'],
};

function State({ d }: Readonly<{ d: Delivery }>) {
  const [label, tone] = STATUSES[d.status];
  return (
    <>
      <StatusChip label={label} tone={tone} />
      {d.error && <Typography variant="caption" color="text.secondary" component="div">{d.error}</Typography>}
      {d.link && <Link variant="caption" href={d.link} target="_blank" rel="noreferrer" sx={{ display: 'block' }}>Open the message</Link>}
    </>
  );
}

export function DeliveriesTab({ meeting }: Readonly<{ meeting: MeetingDetail }>) {
  const { org } = usePortal();
  const act = useAct();
  const { data, error, reload } = useApi<{ items: Delivery[] }>(deliveriesPath(org.slug, meeting.id));
  usePolling(reload, { intervalMs: 10_000, enabled: data !== null && data.items.some((d) => d.status === 'waiting' || d.status === 'sending') });
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  const change = async (d: Delivery, action: 'retry' | 'cancel', done: string) => {
    await act(() => changeDelivery(org.slug, meeting.id, d.id, action), done);
    reload();
  };
  return (
    <Stack spacing={1.5}>
      <Rows
        label="Where the notes were sent" rows={data.items} id={(d) => d.id}
        empty="The notes of this meeting were not sent to anybody. Owners and admins decide in Sending rules who gets them."
        cols={[
          { head: 'To', cell: (d) => d.to, maxWidth: 260 },
          { head: 'By', cell: (d) => CHANNELS[d.channel] },
          { head: 'Rule', cell: (d) => d.rule },
          { head: 'Status', cell: (d) => <State d={d} />, maxWidth: 320 },
          { head: 'When', cell: (d) => when(d.sentAt ?? d.due) },
          {
            head: '',
            cell: (d) => (
              <>
                {d.canRetry && <Button size="small" color="inherit" onClick={() => void change(d, 'retry', 'The notes will be sent again shortly.')} aria-label={`Send again to ${d.to}`}>Send again</Button>}
                {d.canCancel && <Button size="small" color="inherit" onClick={() => void change(d, 'cancel', 'The notes will not be sent.')} aria-label={`Do not send to ${d.to}`}>Cancel</Button>}
              </>
            ),
          },
        ]}
      />
    </Stack>
  );
}
