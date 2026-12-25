/** What people were asked for and sent, for owners and admins, and asking for more. */
import { DataTable, FormAutocomplete, FormCheckboxes, FormDate, FormDialog, FormText, msg, notifySuccess, notifyWarning, request, t, useApi, useParam, usePortal, useSchemaForm, type ColumnFilter, type DataColumn, type FetchRows } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useCallback, useMemo, useRef, useState } from 'react';
import { membersPath, type Person } from '../api.ts';
import { nameOf } from '../people.tsx';
import { askPeople, papersPath, settingsPath, type Papers, type Settings } from './api.ts';
import { PaperDialog } from './PaperDialog.tsx';
import { askSchema } from './schemas.ts';
import { PaperStatus, statusWord } from './words.tsx';

type Row = Papers['items'][number];
const STATES = { todo: msg('Waits for you'), waiting: msg('Waits for them'), done: msg('Done') };
/** The page opens with what needs a decision. */
const FIRST: ColumnFilter[] = [{ field: 'state', op: 'in', values: ['todo'] }];
const personOf = (p: Row) => (p.name ? `${p.name} (${p.person})` : p.person);

export function PaperQueue() {
  const { org } = usePortal();
  const [open, setOpen] = useParam('document');
  const [asking, setAsking] = useState(false);
  const reload = useRef<(() => void) | null>(null);
  const settings = useApi<Settings>(settingsPath(org.slug)).data;
  const columns = useMemo<DataColumn<Row>[]>(() => {
    const fixed = { sortable: false, filterable: false };
    return [
      { field: 'person', header: t('Person'), value: personOf, hideable: false, ...fixed },
      { field: 'kind', header: t('Document'), type: 'enum', options: settings?.kinds.map((k) => ({ value: k.key, label: k.label })), sortable: false, render: (p) => p.label, exportValue: (p) => p.label },
      { field: 'number', header: t('Number'), render: (p) => p.number || '—', ...fixed },
      { field: 'state', header: t('State'), type: 'enum', options: Object.entries(STATES).map(([value, label]) => ({ value, label: t(label) })), sortable: false, render: (p) => <PaperStatus of={p} />, exportValue: statusWord },
      { field: 'sentAt', header: t('Sent'), type: 'datetime', ...fixed },
    ];
  }, [settings]);
  const fetchRows = useCallback<FetchRows<Row>>(async (query, signal) => {
    const { items, total } = await request<Papers>(papersPath(org.slug, query), { signal });
    return { rows: items, total };
  }, [org.slug]);
  const again = () => reload.current!();
  return (
    <Stack spacing={2}>
      {settings?.ready === false && <Alert severity="warning">Documents cannot be sent yet: this server has no key to seal them with (ADMIN_SEAL_KEY). Ask the DashApp team.</Alert>}
      <DataTable<Row>
        tableId="admin-identity"
        ariaLabel={t('Documents')}
        columns={columns}
        fetchRows={fetchRows}
        getRowId={(p) => p.id}
        rowLabel={(p) => `${p.label}, ${p.person}`}
        initialFilters={FIRST}
        refetchRef={reload}
        onRowClick={(p) => setOpen(p.id)}
        searchPlaceholder={t('Search by address')}
        emptyText={t('No documents here.')}
        toolbarActions={settings?.ready && <Button variant="contained" onClick={() => setAsking(true)}>Ask for documents</Button>}
      />
      {open && <PaperDialog id={open} kinds={settings?.kinds ?? []} onClose={() => { setOpen(null); again(); }} />}
      {asking && <AskDialog settings={settings!} onClose={() => setAsking(false)} onAsked={() => { setAsking(false); again(); }} />}
    </Stack>
  );
}

function AskDialog({ settings, onClose, onAsked }: Readonly<{ settings: Settings; onClose: () => void; onAsked: () => void }>) {
  const { org } = usePortal();
  const members = useApi<{ items: Person[] }>(membersPath(org.slug)).data?.items ?? [];
  const form = useSchemaForm(askSchema, {
    defaultValues: { people: [] as string[], kinds: [] as string[], note: '', dueOn: '' },
    onSubmit: async (v) => {
      const { asked, skipped } = await askPeople(org.slug, v);
      if (asked > 0) notifySuccess(`Asked. Documents asked for: ${asked}.`);
      if (skipped.length > 0) notifyWarning(skipped.map((s) => `${s.person}, ${s.label}: ${s.why}`).join(' '));
      onAsked();
    },
  });
  return (
    <FormDialog title="Ask for documents" description="Each person gets one email. Members send the document here; the team adds those of a partner's people." form={form} submitLabel="Ask" busyLabel="Asking…" onClose={onClose}>
      <FormAutocomplete name="people" label="People" hint="Members, or addresses of people who work for a partner" multiple freeSolo options={members.filter((m) => m.status === 'active').map((m) => ({ value: m.email, label: nameOf(m) }))} />
      <FormCheckboxes name="kinds" label="Documents" options={settings.kinds.filter((k) => k.on).map((k) => ({ value: k.key, label: k.label }))} />
      <FormText name="note" label="Message" hint="Say why you need it." multiline minRows={2} />
      <FormDate name="dueOn" label="Needed by" />
    </FormDialog>
  );
}
