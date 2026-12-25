/**
 * API keys: make a key (shown once, with a copy button), rotate it (a new key takes over, the old one stops at once)
 * and revoke it, and choose which records it may use. Only the first characters of a key are kept, so a lost key is rotated, never shown again.
 */
import {
  type DataColumn, formatDate, FormDate, FormDialog, FormSelect, FormText, listQuery, moduleApi, ModuleDataTable, notifySuccess, type PortalRecord, type RecordPage, SectionHeader, t, useApi,
  usePortal, useSchemaForm, withQuery, MoreFields,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useCallback, useMemo, useRef, useState } from 'react';
import { createKey, localToday, revokeKey, rotateKey, str, type Issued } from './api.ts';
import { accessText, AccessDialog, RecordAccessPicker } from './RecordAccess.tsx';
import { arranged, KeyHint, ReadOnly, ScopePicker, SecretDialog, State, useManager, useModule, when } from './common.tsx';
import { keySchema } from './schemas.ts';

type Column = DataColumn<PortalRecord>;
type Filter = 'active' | 'revoked' | '';
type Confirm = { kind: 'rotate' | 'revoke'; key: PortalRecord };

const ORDER = ['name', 'client', 'keyPrefix', 'scopes', 'records', 'createdBy', 'createdAt', 'lastUsedAt', 'expiresOn', 'status'];
/** Columns that are not fields of their own. */
const made = (): Column[] => [
  { field: 'records', header: t('Records'), sortable: false, filterable: false, render: (r) => accessText(r) },
  { field: 'createdBy', header: 'Made by', sortable: false, filterable: false },
  { field: 'createdAt', header: 'Made', type: 'datetime', filterable: false },
];

/** Expired: still active on paper, but its last day has passed. */
export const isExpired = (key: PortalRecord, today: string) => key.values.status === 'active' && str(key.values.expiresOn) !== '' && str(key.values.expiresOn) < today;

export function ApiKeys({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const reload = useRef<(() => void) | null>(null);
  const [filter, setFilter] = useState<Filter>('active');
  const [creating, setCreating] = useState(false);
  const [issued, setIssued] = useState<{ title: string; secret: string } | null>(null);
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const [access, setAccess] = useState<PortalRecord | null>(null);
  const today = localToday();
  const external = useMemo(() => (filter ? [{ field: 'status', op: 'eq' as const, value: filter }] : []), [filter]);

  const columns = useCallback((all: Column[]): Column[] => {
    const shown = arranged([...all.map((c) => (c.field === 'status' ? { ...c, filterable: false } : c)), ...made()], ORDER, {
      keyPrefix: (r) => <Typography component="span" variant="body2" sx={{ fontFamily: 'monospace' }}>{`${str(r.values.keyPrefix)}…`}</Typography>,
      lastUsedAt: (r) => when(str(r.values.lastUsedAt)),
      expiresOn: (r) => (str(r.values.expiresOn) ? formatDate(str(r.values.expiresOn)) : 'Never'),
      status: (r) => <State value={isExpired(r, today) ? 'expired' : str(r.values.status)} />,
    });
    if (!manager) return shown;
    const actions: Column = {
      field: 'actions', header: 'Actions', type: 'actions',
      render: (r) => r.values.status === 'active' && (
        <Stack direction="row">
          <Button size="small" color="inherit" onClick={() => setAccess(r)}>{t('Records')}</Button>
          <Button size="small" color="inherit" onClick={() => setConfirm({ kind: 'rotate', key: r })}>Rotate</Button>
          <Button size="small" color="error" onClick={() => setConfirm({ kind: 'revoke', key: r })}>Revoke</Button>
        </Stack>
      ),
    };
    return [...shown, actions];
  }, [manager, today]);

  const done = (result: Issued, heading: string) => {
    setIssued({ title: heading, secret: result.secret });
    reload.current!();
  };

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Keys let your apps and partners call the organization's API. A key is shown once: copy it when you make it."
        actions={manager && <Button variant="contained" color="inherit" onClick={() => setCreating(true)}>Create key</Button>}
      />
      {!manager && <ReadOnly what="make, rotate or revoke keys" />}
      <Tabs value={filter} onChange={(_, v: Filter) => setFilter(v)} aria-label="Key status">
        <Tab value="active" label="Active" />
        <Tab value="revoked" label="Revoked" />
        <Tab value="" label="All" />
      </Tabs>
      <ModuleDataTable
        module={useModule('api-keys')} tableId="developers-api-keys" columns={columns} externalFilters={external} refetchRef={reload}
        emptyText={filter === 'revoked' ? 'No revoked keys.' : 'No API keys yet. Create one to call the API.'}
      />
      {creating && <CreateKeyDialog today={today} onClose={() => setCreating(false)} onCreated={(r) => { setCreating(false); done(r, 'Key created'); }} />}
      {access && (
        <AccessDialog
          apiKey={access}
          onClose={() => setAccess(null)}
          onDone={() => {
            setAccess(null);
            notifySuccess(t('The key is saved.'));
            reload.current!();
          }}
        />
      )}
      {confirm && (
        <FormDialog
          title={confirm.kind === 'rotate' ? `Rotate “${str(confirm.key.values.name)}”?` : `Revoke “${str(confirm.key.values.name)}”?`}
          description={confirm.kind === 'rotate'
            ? 'A new key with the same name, scopes, access to records and expiry takes over. The old key stops working at once, so update every app that uses it.'
            : 'Apps that use this key stop working at once. This cannot be undone.'}
          submitLabel={confirm.kind === 'rotate' ? 'Rotate key' : 'Revoke key'}
          busyLabel={confirm.kind === 'rotate' ? 'Rotating…' : 'Revoking…'}
          danger
          onClose={() => setConfirm(null)}
          onSubmit={async () => {
            if (confirm.kind === 'rotate') {
              const r = await rotateKey(org.slug, confirm.key.id);
              setConfirm(null);
              done(r, 'Key rotated');
            } else {
              await revokeKey(org.slug, confirm.key.id);
              setConfirm(null);
              reload.current!();
            }
          }}
        >
          <Typography variant="body2" sx={{ fontFamily: 'monospace' }}>{`${str(confirm.key.values.keyPrefix)}…`}</Typography>
        </FormDialog>
      )}
      {issued && <SecretDialog title={issued.title} label="API key" secret={issued.secret} onClose={() => setIssued(null)}><KeyHint /></SecretDialog>}
    </Stack>
  );
}

export function CreateKeyDialog({ today, onClose, onCreated }: Readonly<{ today: string; onClose: () => void; onCreated: (r: Issued) => void }>) {
  const { org } = usePortal();
  const clients = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'api-clients'), listQuery({ filters: { status: 'active' }, sort: { field: 'name', dir: 'asc' }, page: 1, pageSize: 100 })));
  const form = useSchemaForm(keySchema(today), {
    defaultValues: { name: '', client: '', scopes: [], expiresOn: '', notes: '', records: {} },
    onSubmit: async (key) => onCreated(await createKey(org.slug, key)),
  });
  return (
    <FormDialog title="Create API key" description="Name the key after what uses it. With no scopes picked, the key may only read." submitLabel="Create key" busyLabel="Creating…" onClose={onClose} form={form}>
      <FormText name="name" label="Name" required autoFocus hint="Such as CI deploys or the billing sync." />
      <ScopePicker />
      <MoreFields title={t('Limits and access')}>
        <Stack spacing={2.5}>
          <FormSelect name="client" label="API client" hint="Optional. A suspended client stops its keys, and a key never may more than its client.">
            <MenuItem value="">None</MenuItem>
            {(clients.data?.items ?? []).map((c) => <MenuItem key={c.id} value={c.id}>{str(c.values.name)}</MenuItem>)}
          </FormSelect>
          <RecordAccessPicker />
          <FormDate name="expiresOn" label="Expires" min={today} hint="Leave empty for a key that does not expire." />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="notes" label="Notes" multiline minRows={2} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
