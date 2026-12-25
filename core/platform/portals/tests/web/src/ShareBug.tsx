/** Links that let somebody outside the organization read one bug: make one, copy it while it is shown, and revoke those that still work. */
import { FormDialog, formatDate, FormSelect, Loading, notifySuccess, orgApi, Problem, request, useApi, usePortal, useSchemaForm, withQuery } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { BugShare } from './api.ts';
import { Snippet } from './Ci.tsx';
import { Chip, Rows, useAct } from './common.tsx';
import { shareSchema } from './schemas.ts';

const LASTS = [{ value: '7', label: '7 days' }, { value: '30', label: '30 days' }, { value: '365', label: 'A year' }];

export function ShareBug({ id, onClose }: Readonly<{ id: string; onClose: () => void }>) {
  const { org } = usePortal();
  const base = orgApi(org.slug);
  const { busy, act } = useAct();
  const [address, setAddress] = useState('');
  const { data, error, reload } = useApi<{ items: BugShare[] }>(withQuery(`${base}/links`, new URLSearchParams({ kind: 'bug', subject: id }).toString()));
  const form = useSchemaForm(shareSchema, {
    defaultValues: { expiresInDays: '30' },
    onSubmit: async (share) => {
      const made = await request<BugShare & { url: string }>(`${base}/bugs/${id}/share`, { method: 'POST', body: share });
      setAddress(made.url);
      notifySuccess('Link made.');
      reload();
    },
  });
  const revoke = (link: string) => act(async () => {
    await request(`${base}/links/${link}/revoke`, { method: 'POST' });
    reload();
  }, 'The link no longer works.');

  return (
    <FormDialog
      form={form} title="Share this bug" submitLabel="Make a link" onClose={onClose}
      description="Whoever has the link reads the title, what happens, the steps, the status and the day it is due, without signing in. People, files, the stack and the ticket are never shown."
    >
      <FormSelect name="expiresInDays" label="Works for" options={LASTS} none="Until it is revoked" />
      {address && (
        <>
          <Snippet label="The link" text={address} />
          <Typography variant="caption">Copy it now: it is not shown again.</Typography>
        </>
      )}
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && data.items.length > 0 && (
        <Rows label="Links" heads={['Made', 'Works until', 'State', '']}>
          {data.items.map((link) => (
            <TableRow key={link.id}>
              <TableCell>{formatDate(link.createdAt)} by {link.createdBy}</TableCell>
              <TableCell>{link.expiresAt ? formatDate(link.expiresAt) : 'No end date'}</TableCell>
              <TableCell><Chip value={link.status} /></TableCell>
              <TableCell>{link.status === 'active' && <Button color="error" disabled={busy} onClick={() => void revoke(link.id)}>Revoke</Button>}</TableCell>
            </TableRow>
          ))}
        </Rows>
      )}
    </FormDialog>
  );
}
