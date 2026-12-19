import {
  canManage, type DataColumn, DataTable, errorMessage, FormCheckboxes, FormDateTime, FormDialog, FormSelect, FormText, notifyError, notifySuccess, request, rules as fields, SectionHeader, StatusChip,
  UrlTabs, useApi, useConfirm, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, useState } from 'react';
import { analyticsApi, type DataGrant, type GrantsAnswer } from './api.ts';
import { when } from './format.ts';
import { Readers } from './Readers.tsx';
import { RIGHTS, type Right } from './rights.ts';
import { Loaded } from './Shared.tsx';
import { toInstant } from './TrackingRules.tsx';

const CHOICES = Object.entries(RIGHTS).map(([value, label]) => ({ value, label }));
const rightsOf = (g: DataGrant) => g.rights.map((r) => RIGHTS[r as Right] ?? r).join(', ');

/** What a grant does now: it holds until a day, it ended by itself, or somebody ended it. */
export function grantLine(g: DataGrant): string {
  if (g.holds) return `Until ${when(g.endsAt)}`;
  return g.endedAt ? `Ended by ${g.endedBy} on ${when(g.endedAt)}` : `Ended on ${when(g.endsAt)}`;
}

const schema = y.object({
  email: y.string().required('Choose who'),
  rights: y.array(y.string().defined()).defined().min(1, 'Choose what they may do'),
  endsAt: y.string().required('Choose when it ends'),
  reason: fields.text(300).required('Say why').min(3, 'Say why'),
});

function GiveDialog({ members, onClose, onSaved }: Readonly<{ members: string[]; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(schema, {
    defaultValues: { email: '', rights: ['people'], endsAt: '', reason: '' },
    onSubmit: async ({ endsAt, ...v }) => {
      await request(analyticsApi(org.slug, 'grants'), { method: 'POST', body: { ...v, endsAt: toInstant(endsAt) } });
      notifySuccess(`${v.email} has access.`);
      onClose();
      onSaved();
    },
  });
  return (
    <FormDialog title="Give access" description="For one member and some days. It ends by itself, and every step is in the audit log." submitLabel="Give access" form={form} onClose={onClose}>
      <FormSelect name="email" label="Member" options={members.map((value) => ({ value, label: value }))} />
      <FormCheckboxes name="rights" label="They may" options={CHOICES} row={false} />
      <FormDateTime name="endsAt" label="Until" hint="At most 90 days." />
      <FormText name="reason" label="Why" />
    </FormDialog>
  );
}

function Grants() {
  const { org } = usePortal();
  const confirm = useConfirm();
  const state = useApi<GrantsAnswer>(analyticsApi(org.slug, 'grants'));
  const [giving, setGiving] = useState(false);
  const { reload } = state;
  const columns = useMemo<Array<DataColumn<DataGrant>>>(() => {
    const end = async (g: DataGrant) => {
      if (!(await confirm({ title: `End the access of ${g.email}?`, message: 'It stops at once.', confirmLabel: 'End access', destructive: true }))) return;
      try {
        await request(analyticsApi(org.slug, `grants/${g.id}/end`), { method: 'POST' });
        notifySuccess('Access ended.');
      } catch (error) {
        notifyError(errorMessage(error));
      }
      reload();
    };
    return [
      { field: 'email', header: 'Member' },
      { field: 'rights', header: 'May', value: rightsOf },
      { field: 'reason', header: 'Why', render: (g) => <>{g.reason}<Typography variant="caption" component="div" color="text.secondary">{`${g.by}, ${when(g.at)}`}</Typography></> },
      { field: 'holds', header: 'State', value: grantLine, render: (g) => <Stack sx={{ alignItems: 'flex-start' }}><StatusChip label={g.holds ? 'Holds' : 'Ended'} tone={g.holds ? 'good' : 'neutral'} /><Typography variant="caption" color="text.secondary">{grantLine(g)}</Typography></Stack> },
      {
        field: 'do', header: '', sortable: false, filterable: false, hideable: false, exportable: false,
        render: (g) => g.holds && <Button size="small" color="error" aria-label={`End the access of ${g.email}`} onClick={() => void end(g)}>End</Button>,
      },
    ];
  }, [confirm, org.slug, reload]);
  return (
    <Loaded state={state}>
      {(d) => (
        <>
          {d.members.length === 0 && <Alert severity="info">Everybody here is an owner or admin and may do all of this already.</Alert>}
          <DataTable
            tableId="analytics-grants" ariaLabel="Access to tracking data" columns={columns} rows={d.grants} getRowId={(g) => g.id} savedViews={false} exportFormats={[]}
            emptyText="Nobody was given access yet."
            toolbarActions={<Button variant="contained" disabled={d.members.length === 0} onClick={() => setGiving(true)}>Give access</Button>}
          />
          {giving && <GiveDialog members={d.members} onClose={() => setGiving(false)} onSaved={reload} />}
        </>
      )}
    </Loaded>
  );
}

/** Who may look at single people, download, change tracking or delete data, beyond the owners and admins. */
export function DataAccess({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Owners and admins may do everything with the tracking data. Give a member what they need, for as long as they need it. Whether every member may look at single people is set under Tracking setup." />
      {canManage(session, org) ? (
        <UrlTabs
          label="Data access"
          items={[
            { value: 'data', label: 'Tracking data', content: <Grants /> },
            { value: 'dashboards', label: 'Ready dashboards', content: <Readers /> },
          ]}
        />
      ) : <Alert severity="info">Only owners and admins give access.</Alert>}
    </Stack>
  );
}
