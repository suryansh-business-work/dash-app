/** Store managers: members of the organization who do in the shop what admins do (decide, refund, delete, change settings) without being admins of the organization. */
import { Card, SectionHeader, StatusChip, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Typography from '@mui/material/Typography';
import { act, Loaded, useShop } from '../common.tsx';
import { send } from './parts.tsx';
import type { Member } from './types.ts';

export function TeamPage({ title }: Readonly<{ title: string }>) {
  const { api, manager } = useShop();
  const state = useApi<{ items: Member[] }>(manager ? `${api}/team` : null);
  const header = <SectionHeader title={title} description="A store manager does what an admin does in the shop: approves, refunds, deletes and changes settings. They get nothing else in the organization." />;
  if (!manager) return <Stack spacing={1.5}>{header}<Alert severity="info">Only owners and admins choose store managers.</Alert></Stack>;
  return (
    <Stack spacing={1.5}>
      {header}
      <Loaded state={state}>
        {({ items }) => items.map((m) => (
          <Card key={m.email}>
            <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
              <Stack sx={{ flexGrow: 1, minWidth: 0 }}>
                <Typography sx={{ fontWeight: 600 }}>{m.name || m.email}</Typography>
                <Typography variant="body2" color="text.secondary">{m.email} · {m.role}</Typography>
              </Stack>
              {m.role === 'member' && !m.seller
                ? <Switch checked={m.storeManager} slotProps={{ input: { 'aria-label': `${m.name || m.email} is a store manager` } }} onChange={async (e) => { if (await act(() => send(`${api}/team/${encodeURIComponent(m.email)}`, { manager: e.target.checked }, 'PUT'), 'Saved.')) state.reload(); }} />
                : <StatusChip label={m.seller ? `Seller: ${m.seller}` : 'Can already'} tone="neutral" />}
            </Stack>
          </Card>
        ))}
      </Loaded>
    </Stack>
  );
}
