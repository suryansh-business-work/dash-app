/**
 * Roles and permissions: the organization's roles, each with a level per portal (no access, view, edit, manage).
 * Pick a role in the table, set its levels in the matrix below it, save. System roles keep their names and cannot be deleted.
 */
import { Card, DataTable, errorMessage, FormDialog, FormSelect, FormText, ScrollBox, SectionHeader, StatusChip, t, useApi, usePortal, useSchemaForm, y, type DataColumn, type PortalRecord } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Radio from '@mui/material/Radio';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useMemo, useState } from 'react';
import { allPath, bool, createRole, deleteRole, LEVELS, matrixOf, savePermissions, str, updateRole, type Level, type Matrix, type Page } from './api.ts';
import { Empty, Loading, Problem, ReadOnly, text, useManager } from './common.tsx';
import { ReasonField } from './forms.tsx';
import { RoleAbout } from './RoleHistory.tsx';
import { keyOf, maybeReason, roleSchema } from './schemas.ts';

const STATUSES = [{ value: 'active', label: 'Active' }, { value: 'archived', label: 'Archived' }];
const same = (a: Matrix, b: Matrix) => {
  const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
  return [...keys].every((k) => (a[k] ?? 'none') === (b[k] ?? 'none'));
};

export function Roles({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const manager = useManager();
  const roles = useApi<Page>(allPath(org.slug, 'roles', 'name'));
  const [selected, setSelected] = useState<string | null>(null);
  const [edits, setEdits] = useState<{ id: string; matrix: Matrix } | null>(null);
  const [fresh, setFresh] = useState<PortalRecord | null>(null);
  const [editing, setEditing] = useState<{ role?: PortalRecord; copy?: PortalRecord } | null>(null);
  const [deleting, setDeleting] = useState<PortalRecord | null>(null);
  const [why, setWhy] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);

  const items = useMemo(() => roles.data?.items ?? [], [roles.data]);
  const listed = items.find((r) => r.id === selected) ?? items[0] ?? null;
  // The record a save answered with, until the list catches up.
  const role = listed && fresh && fresh.id === listed.id && fresh.version > listed.version ? fresh : listed;
  const stored = useMemo(() => (role ? matrixOf(role) : {}), [role]);
  const draft = edits && edits.id === role?.id ? edits.matrix : stored;

  if (roles.loading && !roles.data) return <Loading />;
  if (roles.error && !roles.data) return <Problem error={roles.error} retry={roles.reload} />;

  const set = (role: PortalRecord, portal: string, level: Level) => {
    setSaved(false);
    const next = { ...draft };
    if (level === 'none') delete next[portal];
    else next[portal] = level;
    setEdits({ id: role.id, matrix: next });
  };
  const save = async (role: PortalRecord) => {
    setBusy(true);
    setProblem(null);
    try {
      setFresh(await savePermissions(org.slug, role, draft, why));
      setEdits(null);
      setWhy('');
      setSaved(true);
      roles.reload();
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  const dirty = !same(draft, stored);
  const columns: DataColumn<PortalRecord>[] = [
    { field: 'name', header: t('Role'), value: (r) => r.values.name, hideable: false },
    { field: 'key', header: t('Key'), value: (r) => r.values.key },
    { field: 'description', header: t('Description'), value: (r) => r.values.description, hidden: true },
    { field: 'permissionCount', header: t('Portals'), type: 'number', value: (r) => num(r.values.permissionCount) },
    { field: 'system', header: t('System'), type: 'boolean', value: (r) => bool(r.values.system) },
    { field: 'status', header: t('Status'), type: 'enum', options: STATUSES, value: (r) => str(r.values.status) || 'active' },
  ];

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="What each role may do in every portal. Give someone a role on their page under Members. View makes a member only read in that portal; a portal without a level stays as it is for them."
        actions={manager && <Button variant="contained" color="inherit" onClick={() => setEditing({})}>New role</Button>}
      />
      {!manager && <ReadOnly />}
      {items.length === 0 ? (
        <Card><Empty>No roles yet. Add one to give a group of members the same access.</Empty></Card>
      ) : (
        <>
          <DataTable<PortalRecord>
            tableId="admin-roles"
            ariaLabel={t('Roles')}
            columns={columns}
            rows={items}
            getRowId={(r) => r.id}
            rowLabel={(r) => str(r.values.name)}
            rowTone={(r) => (r.id === role?.id ? 'info' : undefined)}
            onRowClick={(r) => setSelected(r.id)}
            defaultPageSize={10}
            searchPlaceholder={t('Search roles')}
          />
          {role && (
            <Stack spacing={2}>
              <Card
                title={str(role.values.name)}
                action={manager && (
                  <Stack direction="row" spacing={1}>
                    <Button size="small" color="inherit" onClick={() => setEditing({ role })}>Edit details</Button>
                    <Button size="small" color="inherit" onClick={() => setEditing({ copy: role })}>Copy</Button>
                    {!bool(role.values.system) && <Button size="small" color="error" onClick={() => setDeleting(role)}>Delete</Button>}
                  </Stack>
                )}
              >
                <Stack direction="row" spacing={1} sx={{ mb: 1, alignItems: 'center' }}>
                  <Typography variant="body2" color="text.secondary">Key: {str(role.values.key)}</Typography>
                  {bool(role.values.system) && <StatusChip label="System" tone="info" />}
                  {role.values.status === 'archived' && <StatusChip label="Archived" />}
                </Stack>
                {str(role.values.description) && <Typography variant="body2">{str(role.values.description)}</Typography>}
              </Card>
              <Card
                title="Permissions"
                action={manager && <Button variant="contained" color="inherit" size="small" disabled={!dirty || busy} onClick={() => void save(role)}>{busy ? 'Saving…' : 'Save permissions'}</Button>}
              >
                {problem && <Alert severity="error" sx={{ mb: 1 }}>{problem}</Alert>}
                {saved && !dirty && <Alert severity="success" sx={{ mb: 1 }}>Permissions saved.</Alert>}
                <ScrollBox label="Permission matrix">
                  <Table size="small" aria-label="Permission matrix">
                    <TableHead>
                      <TableRow>
                        <TableCell>Portal</TableCell>
                        {LEVELS.map((l) => <TableCell key={l.value} align="center" title={l.hint}>{l.label}</TableCell>)}
                      </TableRow>
                    </TableHead>
                    <TableBody>
                      {session.apps.map((app) => {
                        const current = draft[app.id] ?? 'none';
                        return (
                          <TableRow key={app.id}>
                            <TableCell>{app.name}</TableCell>
                            {LEVELS.map((l) => (
                              <TableCell key={l.value} align="center">
                                <Radio
                                  size="small"
                                  name={`level-${app.id}`}
                                  slotProps={{ input: { 'aria-label': `${app.name}: ${l.label}` } }}
                                  checked={current === l.value}
                                  disabled={!manager}
                                  onChange={() => set(role, app.id, l.value)}
                                />
                              </TableCell>
                            ))}
                          </TableRow>
                        );
                      })}
                    </TableBody>
                  </Table>
                </ScrollBox>
                {dirty && <TextField label="Reason (optional)" value={why} onChange={text(setWhy)} helperText="Kept in the history of the role." size="small" fullWidth sx={{ mt: 1.5 }} />}
              </Card>
              {manager && <RoleAbout key={`${role.id}/${role.version}`} id={role.id} />}
            </Stack>
          )}
        </>
      )}
      {editing && (
        <RoleDialog
          {...editing}
          onClose={() => setEditing(null)}
          onDone={(r) => {
            setEditing(null);
            setSelected(r.id);
            roles.reload();
          }}
        />
      )}
      {deleting && (
        <DeleteDialog
          role={deleting}
          onClose={() => setDeleting(null)}
          onDone={() => {
            setDeleting(null);
            setSelected(null);
            roles.reload();
          }}
        />
      )}
    </Stack>
  );
}

const WHY = y.object({ reason: maybeReason() });
const num = (v: unknown) => (typeof v === 'number' ? v : 0);

function DeleteDialog({ role, onClose, onDone }: Readonly<{ role: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(WHY, {
    defaultValues: { reason: '' },
    onSubmit: async ({ reason }) => {
      await deleteRole(org.slug, role, reason);
      onDone();
    },
  });
  return (
    <FormDialog
      title="Delete role"
      description={`Delete “${str(role.values.name)}”? Members who hold it lose what it gives them. Its history stays.`}
      submitLabel="Delete"
      busyLabel="Deleting…"
      danger
      form={form}
      onClose={onClose}
    >
      <ReasonField label="Reason (optional)" />
    </FormDialog>
  );
}

/** A new role, one that starts with the permissions of `copy`, or the details of `role`. */
export function RoleDialog({ role, copy, onClose, onDone }: Readonly<{ role?: PortalRecord; copy?: PortalRecord; onClose: () => void; onDone: (r: PortalRecord) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(roleSchema, {
    defaultValues: {
      name: str(role?.values.name),
      key: str(role?.values.key),
      description: str((role ?? copy)?.values.description),
      status: str(role?.values.status) || 'active',
    },
    onSubmit: async (values) => onDone(role ? await updateRole(org.slug, role, values) : await createRole(org.slug, values, copy?.id)),
  });
  const [keyTouched, setKeyTouched] = useState(Boolean(role));
  const system = bool(role?.values.system);

  return (
    <FormDialog
      title={role ? 'Edit role' : 'New role'}
      description={copy && `It starts with the permissions of “${str(copy.values.name)}”. Nobody has it until you give it to them.`}
      submitLabel={role ? 'Save' : 'Add role'}
      form={form}
      onClose={onClose}
    >
      <FormText name="name" label="Name" disabled={system} onChange={(name) => !keyTouched && form.setValue('key', keyOf(name))} />
      <FormText name="key" label="Key" disabled={Boolean(role)} hint="How other portals refer to the role; it cannot change later." onChange={() => setKeyTouched(true)} />
      <FormText name="description" label="Description" multiline minRows={2} />
      <FormSelect name="status" label="Status" disabled={system} options={STATUSES} />
    </FormDialog>
  );
}
