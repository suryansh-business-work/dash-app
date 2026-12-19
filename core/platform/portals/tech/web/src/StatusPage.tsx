/** Status page: whether visitors can open it and where, what is open now, and the page as they see it. */
import { Card, formatDateTime, SectionHeader, StatusChip, useConfirm, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { removeSubscriber, statusLinkPath, statusPath, str, subscribersPath, type StatusDesk, type Subscriber } from './api.ts';
import { Loaded, Rows, Status, useAct } from './common.tsx';
import { PageAddress } from './PageAddress.tsx';
import { StatusBoard } from './PublicStatus.tsx';

const LIVE = ['monitors', 'incidents', 'maintenance'];

export function StatusPage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="One page where your customers see whether your services work. It shows the monitors, incidents and planned work you marked as public; its words are under Settings." />
      <Loaded<StatusDesk> path={statusPath(org.slug)} live={LIVE}>{(desk, reload) => <Desk desk={desk} reload={reload} />}</Loaded>
    </Stack>
  );
}

function Desk({ desk, reload }: Readonly<{ desk: StatusDesk; reload: () => void }>) {
  const { org } = usePortal();
  const { link, page, open, quiet, subscribers, canManage } = desk;
  return (
    <>
      <PageAddress title="Address" name="status page" path={statusLinkPath(org.slug)} link={link} canManage={canManage} opens="anybody with it can read the page." reload={reload} />
      {quiet > 0 && <Alert severity="info">{quiet === 1 ? '1 open incident is' : `${quiet} open incidents are`} not on the page. Switch on &quot;On the status page&quot; in the incident to show it.</Alert>}
      <Card title="Open incidents">
        <Rows
          label="Open incidents" head={['Incident', 'State', 'Last update']} empty="No incident is open."
          rows={open.map(({ incident: i, updates }) => ({ key: i.id, cells: [str(i.values.title), <Status key="s" value={i.values.status} />, updates[0]?.message ?? 'No update yet'] }))}
        />
      </Card>
      <Card title="Emails about incidents">
        <Typography variant="body2">{subscribers === 1 ? '1 confirmed address gets' : `${subscribers} confirmed addresses get`} an email when an incident on the page starts, has news or is over.</Typography>
        {canManage && <Loaded<{ items: Subscriber[] }> path={subscribersPath(org.slug)}>{({ items }, again) => <Subscribers items={items} reload={() => { again(); reload(); }} />}</Loaded>}
      </Card>
      <Typography variant="h2">What visitors see</Typography>
      {page.services.length === 0 && <Alert severity="info">No monitor is on the page yet. Add a monitor and switch on &quot;On the status page&quot;.</Alert>}
      <StatusBoard page={page} />
    </>
  );
}

function Subscribers({ items, reload }: Readonly<{ items: Subscriber[]; reload: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const { act } = useAct();
  const remove = async (s: Subscriber) => {
    const sure = await confirm({ title: `Remove ${s.email}?`, message: 'It gets no more emails about incidents, until somebody asks for them on the page again.', confirmLabel: 'Remove', destructive: true });
    if (sure) await act(() => removeSubscriber(org.slug, s.id).then(reload), 'Removed.');
  };
  return (
    <Rows
      label="Subscribers" head={['Email', 'Asked', 'State', 'Remove']} empty="Nobody has asked yet."
      rows={items.map((s) => ({
        key: s.id,
        cells: [
          s.email, formatDateTime(s.askedAt), s.confirmed ? <StatusChip key="s" label="Confirmed" tone="good" /> : <StatusChip key="s" label="Not confirmed yet" />,
          <Button key="r" color="error" aria-label={`Remove ${s.email}`} onClick={() => void remove(s)}>Remove</Button>,
        ],
      }))}
    />
  );
}
