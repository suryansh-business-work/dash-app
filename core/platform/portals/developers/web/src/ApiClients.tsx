/**
 * API clients: the apps and partners that call the API. A client is made together with its first key, says what its
 * keys may do and how often, and shows how its last calls went. Suspending it stops all its keys at once.
 */
import {
  type ConfirmOptions, type DataColumn, FormDate, FormDialog, FormSelect, FormText, ModuleDataTable, notifySuccess, type PortalRecord, SectionHeader, useConfirm, usePortal,
  useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useCallback, useMemo, useRef, useState } from 'react';
import { changeClient, createClient, list, localToday, setClientStatus, str, type Issued } from './api.ts';
import { arranged, KeyHint, ReadOnly, ScopePicker, SecretDialog, State, tried, useManager, useModule, when } from './common.tsx';
import { clientSchema } from './schemas.ts';

type Column = DataColumn<PortalRecord>;
type Status = 'active' | 'suspended' | 'revoked';

const ORDER = ['name', 'environment', 'scopes', 'rateLimit', 'lastSuccessAt', 'lastFailureAt', 'status'];
const TABS = [['active', 'Active'], ['suspended', 'Suspended'], ['revoked', 'Revoked'], ['', 'All']] as const;
/** The calls a client without a limit of its own may make per minute (the server's default). */
const PER_MINUTE = 60;

const ASK: Record<Status, (name: string) => ConfirmOptions> = {
  active: (name) => ({ title: `Let “${name}” call the API again?`, message: 'Its keys work again at once.', confirmLabel: 'Activate client' }),
  suspended: (name) => ({ title: `Suspend “${name}”?`, message: 'All its keys are turned down until you activate it again.', confirmLabel: 'Suspend client', destructive: true }),
  revoked: (name) => ({ title: `Revoke “${name}” for good?`, message: 'All its keys stop working at once. This cannot be undone.', confirmLabel: 'Revoke client', destructive: true }),
};
const DONE: Record<Status, string> = { active: 'The client may call the API again.', suspended: 'The client is suspended.', revoked: 'The client and its keys are revoked.' };

export function ApiClients({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const confirm = useConfirm();
  const reload = useRef<(() => void) | null>(null);
  const [status, setStatus] = useState('active');
  const [form, setForm] = useState<PortalRecord | 'new' | null>(null);
  const [issued, setIssued] = useState<Issued | null>(null);
  const external = useMemo(() => (status ? [{ field: 'status', op: 'eq' as const, value: status }] : []), [status]);

  const move = useCallback(async (r: PortalRecord, to: Status) => {
    if (!(await confirm(ASK[to](str(r.values.name))))) return;
    await tried(async () => {
      await setClientStatus(org.slug, r.id, to);
      notifySuccess(DONE[to]);
      reload.current!();
    });
  }, [confirm, org.slug]);

  const columns = useCallback((all: Column[]): Column[] => {
    const shown = arranged(all.map((c) => (c.field === 'status' ? { ...c, filterable: false } : c)), ORDER, {
      name: (r) => (
        <Box>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{str(r.values.name)}</Typography>
          <Typography variant="caption" color="text.secondary">{str(r.values.contactEmail) || str(r.values.owner)}</Typography>
        </Box>
      ),
      rateLimit: (r) => `${String(r.values.rateLimit ?? PER_MINUTE)} per minute`,
      lastSuccessAt: (r) => when(str(r.values.lastSuccessAt)),
      lastFailureAt: (r) => (
        <Box>
          {when(str(r.values.lastFailureAt))}
          <Typography variant="caption" color="text.secondary" component="div">{str(r.values.lastError)}</Typography>
        </Box>
      ),
      status: (r) => <State value={str(r.values.status)} />,
    });
    if (!manager) return shown;
    const actions: Column = {
      field: 'actions', header: 'Actions', type: 'actions',
      render: (r) => r.values.status !== 'revoked' && (
        <Stack direction="row">
          <Button size="small" color="inherit" onClick={() => setForm(r)}>Edit</Button>
          {r.values.status === 'suspended'
            ? <Button size="small" color="inherit" onClick={() => void move(r, 'active')}>Activate</Button>
            : <Button size="small" color="inherit" onClick={() => void move(r, 'suspended')}>Suspend</Button>}
          <Button size="small" color="error" onClick={() => void move(r, 'revoked')}>Revoke</Button>
        </Stack>
      ),
    };
    return [...shown, actions];
  }, [manager, move]);

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Every app or partner that calls the API: what it may do, how often, and how its last calls went."
        actions={manager && <Button variant="contained" color="inherit" onClick={() => setForm('new')}>New client</Button>}
      />
      {!manager && <ReadOnly what="make or change API clients" />}
      <Tabs value={status} onChange={(_, v: string) => setStatus(v)} aria-label="Client status">
        {TABS.map(([value, label]) => <Tab key={label} value={value} label={label} />)}
      </Tabs>
      <ModuleDataTable module={useModule('api-clients')} tableId="developers-api-clients" columns={columns} externalFilters={external} refetchRef={reload} emptyText="No API clients here yet." />
      {form && (
        <ClientForm
          client={form === 'new' ? null : form}
          onClose={() => setForm(null)}
          onDone={(made) => {
            setForm(null);
            setIssued(made);
            if (!made) notifySuccess('The client is saved.');
            reload.current!();
          }}
        />
      )}
      {issued && <SecretDialog title="Client and key created" label="API key" secret={issued.secret} onClose={() => setIssued(null)}><KeyHint /></SecretDialog>}
    </Stack>
  );
}

const NEW = { name: '', owner: '', contactEmail: '', environment: 'sandbox', scopes: ['read'], rateLimit: String(PER_MINUTE), notes: '', expiresOn: '' };
/** Scopes of older clients that open nothing any more are dropped when the form is saved. */
const USED = ['read', 'write', 'events', 'webhooks'];

function draftOf(client: PortalRecord | null): typeof NEW {
  if (!client) return NEW;
  const v = client.values;
  return {
    name: str(v.name), owner: str(v.owner), contactEmail: str(v.contactEmail), environment: str(v.environment),
    scopes: list(v.scopes).filter((s) => USED.includes(s)), rateLimit: String(v.rateLimit ?? PER_MINUTE), notes: str(v.notes), expiresOn: '',
  };
}

/** One form to make a client (with its first key) and to change it. `onDone` gets the new key, or null after a change. */
export function ClientForm({ client, onClose, onDone }: Readonly<{ client: PortalRecord | null; onClose: () => void; onDone: (made: Issued | null) => void }>) {
  const { org } = usePortal();
  const today = localToday();
  const form = useSchemaForm(clientSchema(today), {
    defaultValues: draftOf(client),
    onSubmit: async (values) => {
      if (client) {
        await changeClient(org.slug, client.id, { ...values, version: client.version });
        onDone(null);
      } else onDone(await createClient(org.slug, values));
    },
  });

  return (
    <FormDialog
      title={client ? `Edit “${str(client.values.name)}”` : 'New API client'}
      description={client ? 'What you change here counts for all its keys at once.' : 'The client gets its first key with these scopes. You see the key once, right after.'}
      submitLabel={client ? 'Save' : 'Create client and key'}
      busyLabel={client ? 'Saving…' : 'Creating…'}
      onClose={onClose}
      form={form}
    >
      <FormText name="name" label="Name" required autoFocus hint="The app or partner, such as the billing sync." />
      <FormText name="rateLimit" label="Requests per minute" required slotProps={{ htmlInput: { inputMode: 'numeric' } }} hint="More calls than this are turned down with 429." />
      <ScopePicker />
      <MoreFields title={t('Who looks after it')}>
        <Stack spacing={2.5}>
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
            <FormText name="owner" label="Owner" hint="Who looks after it." />
            <FormText name="contactEmail" label="Contact email" type="email" />
          </Stack>
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormSelect name="environment" label="Environment" options={[{ value: 'sandbox', label: 'Sandbox' }, { value: 'production', label: 'Production' }]} />
          {!client && <FormDate name="expiresOn" label="Key expires" min={today} hint="Leave empty for a key that does not expire." />}
          <FormText name="notes" label="Notes" multiline minRows={2} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
