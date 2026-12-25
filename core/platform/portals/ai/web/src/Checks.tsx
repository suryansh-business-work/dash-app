/**
 * Uploaded pictures the AI looked at: what it said, the picture itself, looking again, and the person's final word. A
 * picture of another portal stays there: this page links to it, and that portal decides who opens it.
 */
import {
  ChangeLogButton, type DataColumn, DataTable, DetailDrawer, errorMessage, fileUrl, FormDialog, FormFile, FormText, KeyValues, moduleColumns, notifySuccess, type PortalRecord, SectionHeader,
  staffByEmails, StatusChip, type Tone, useConfirm, useModuleRows, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import { useCallback, useMemo, useRef, useState } from 'react';
import { deleteRecord, lookAgain, num, saveRecord, settleCheck, str, type Refusal } from './api.ts';
import { Words } from './assistantParts.tsx';
import { ms, useAct, useIsAdmin, when } from './common.tsx';
import { LimitDialog, limitOf } from './LimitDialog.tsx';
import { pictureSchema } from './schemas.ts';
import { UploadNotice } from './UploadNotice.tsx';

const RISK: Record<string, { label: string; tone: Tone }> = { low: { label: 'Low risk', tone: 'good' }, medium: { label: 'Medium risk', tone: 'warn' }, high: { label: 'High risk', tone: 'bad' } };
const STATUS: Record<string, { label: string; tone: Tone }> = { failed: { label: 'Could not be checked', tone: 'bad' }, skipped: { label: 'Not checked', tone: 'neutral' } };
const ACTION: Record<string, string> = { none: 'Nothing yet', allowed: 'Let through', flagged: 'Waits for a person', blocked: 'Blocked' };

/** What the check says: its risk, or why there is none. */
function Result({ record: { values: v } }: Readonly<{ record: PortalRecord }>) {
  const seen = STATUS[str(v.status)] ?? RISK[str(v.risk)] ?? { label: 'Waits for its check', tone: 'info' as const };
  return <StatusChip label={seen.label} tone={seen.tone} />;
}

const picture = (r: PortalRecord) => r.values.image as { id: string } | null | undefined;
/** Is the picture held by another portal? */
const elsewhere = (r: PortalRecord) => r.source?.includes('.files:') === true;
const HELD = ['flagged', 'blocked'];

function Picture({ record, size }: Readonly<{ record: PortalRecord; size: 'small' | 'large' }>) {
  const { org } = usePortal();
  const file = picture(record);
  if (!file) return size === 'small' ? '—' : null;
  const name = str(record.values.fileName);
  return size === 'small'
    ? <Box component="img" src={fileUrl(org.slug, file.id)} alt="" loading="lazy" sx={{ width: 48, height: 48, objectFit: 'cover', borderRadius: 1, display: 'block' }} />
    : <Box component="img" src={fileUrl(org.slug, file.id)} alt={`The picture ${name}`} sx={{ maxWidth: '100%', maxHeight: 420, objectFit: 'contain', borderRadius: 1 }} />;
}

function Check({ record: r, who, onChanged, onClose }: Readonly<{ record: PortalRecord; who: string; onChanged: (r: PortalRecord | null) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const admin = useIsAdmin();
  const act = useAct();
  const confirm = useConfirm();
  const [looking, setLooking] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [limit, setLimit] = useState<Refusal | null>(null);
  const v = r.values;
  const again = async () => {
    setLooking(true);
    setProblem(null);
    try {
      onChanged(await lookAgain(org.slug, r.id));
    } catch (err) {
      const refused = limitOf(err);
      if (refused) setLimit(refused);
      else setProblem(errorMessage(err));
    }
    setLooking(false);
  };
  const settle = async (allow: boolean) => {
    const yes = await confirm(allow
      ? { title: 'Let it through?', message: 'Your decision counts, whatever the AI said.', confirmLabel: 'Let it through' }
      : { title: 'Block it?', message: 'Your decision counts, whatever the AI said.', confirmLabel: 'Block it', destructive: true });
    if (!yes) return;
    await act(async () => onChanged(await settleCheck(org.slug, r.id, allow)), allow ? 'Let through.' : 'Blocked.');
  };
  const remove = async () => {
    const yes = await confirm({ title: 'Delete this check?', message: 'The picture goes with it. The upload it came from stays.', confirmLabel: 'Delete', destructive: true });
    if (yes) await act(async () => {
      await deleteRecord(org.slug, 'checks', r.id);
      onChanged(null);
    }, 'Deleted.');
  };
  const took = num(v.durationMs);
  return (
    <DetailDrawer
      open onClose={onClose} title={str(v.fileName)} subtitle={`${who || 'Nobody named'}, ${when(r.createdAt)}`}
      footer={admin && (
        <>
          <Button color="inherit" onClick={() => void remove()}>Delete</Button>
          <Button color="inherit" variant="outlined" disabled={looking || !(picture(r) || elsewhere(r))} onClick={() => void again()}>{looking ? 'Checking…' : v.status === 'pending' ? 'Check now' : 'Check again'}</Button>
          {v.action !== 'blocked' && <Button color="error" onClick={() => void settle(false)}>Block it</Button>}
          {v.action !== 'allowed' && <Button variant="contained" onClick={() => void settle(true)}>Let it through</Button>}
        </>
      )}
    >
      <Stack spacing={2}>
        {problem && <Alert severity="error">{problem}</Alert>}
        {elsewhere(r) && HELD.includes(str(v.action)) && <Alert severity="info">Its portal holds the picture back: only owners and admins open it until you let it through.</Alert>}
        <Picture record={r} size="large" />
        {elsewhere(r) && str(v.url) && <Link href={str(v.url)} target="_blank" rel="noopener">Open the picture in its portal</Link>}
        <KeyValues
          items={[
            ['Result', <Result key="r" record={r} />], ['What happened', ACTION[str(v.action)]], ['Where', str(v.folder)],
            ['Checked', when(str(v.checkedAt))], ['Model', str(v.model)], ['Took', took === null ? '—' : ms(took)],
          ]}
        />
        {str(v.summary) && <Words>{str(v.summary)}</Words>}
        {str(v.error) && <Alert severity="warning">{str(v.error)}</Alert>}
      </Stack>
      {limit && <LimitDialog refusal={limit} onClose={() => setLimit(null)} />}
    </DetailDrawer>
  );
}

function AddDialog({ onDone, onClose }: Readonly<{ onDone: () => void; onClose: () => void }>) {
  const { org, session } = usePortal();
  const form = useSchemaForm(pictureSchema, {
    defaultValues: { image: [], folder: '' },
    onSubmit: async ({ image: [file], folder }) => {
      await saveRecord(org.slug, 'checks', { fileName: file!.name, image: { id: file!.id }, folder, surface: 'portal', uploadedBy: session.user.email });
      notifySuccess('Added. It is checked within a minute or two.');
      onDone();
    },
  });
  return (
    <FormDialog title="Have a picture checked" description="It counts against your own AI allowance." submitLabel="Add" onClose={onClose} form={form}>
      <UploadNotice />
      <FormFile name="image" label="Picture" accept={['image/png', 'image/jpeg', 'image/webp']} maxSizeMb={3} required />
      <FormText name="folder" label="Where it is used (optional)" />
    </FormDialog>
  );
}

type Columns = DataColumn<PortalRecord>[];
const DRAWN: Record<string, DataColumn<PortalRecord>['render']> = { risk: (r) => <Result record={r} />, action: (r) => ACTION[str(r.values.action)] };

export function Checks({ title }: Readonly<{ title: string }>) {
  const { definition, org } = usePortal();
  const admin = useIsAdmin();
  const reload = useRef<(() => void) | null>(null);
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const [adding, setAdding] = useState(false);
  const module = definition.modules.find((m) => m.id === 'checks')!;
  const load = useModuleRows(module);
  const names = useRef(new Map<string, string>());
  const who = useCallback((r: PortalRecord) => {
    const email = str(r.values.uploadedBy);
    return names.current.get(email) ?? email;
  }, []);
  // The names come with the rows; without them the addresses are shown.
  const fetchRows = useCallback<typeof load>(async (query, signal) => {
    const page = await load(query, signal);
    const unknown = page.rows.map((r) => str(r.values.uploadedBy)).filter((email) => !names.current.has(email));
    const people = await staffByEmails(org.slug, unknown, signal).catch(() => []);
    for (const p of people) if (p.name) names.current.set(p.email, p.name);
    return page;
  }, [load, org.slug]);
  const columns = useMemo((): Columns => [
    { field: 'image', header: 'Picture', sortable: false, filterable: false, render: (r) => <Picture record={r} size="small" /> },
    ...moduleColumns(module).map((c) => ({ ...c, render: c.field === 'uploadedBy' ? who : DRAWN[c.field] ?? c.render })),
  ], [module, who]);
  const changed = (r: PortalRecord | null) => {
    setOpen(r);
    setAdding(false);
    reload.current!();
  };
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Pictures the AI looked at after they were uploaded. A doubtful one waits until a person decides."
        actions={admin && <Button variant="contained" onClick={() => setAdding(true)}>Check a picture</Button>}
      />
      <DataTable
        tableId="ai.checks" ariaLabel={module.name} columns={columns} fetchRows={fetchRows} getRowId={(r) => r.id} rowLabel={(r) => str(r.values.fileName)} refetchRef={reload}
        defaultSort={module.defaultSort} onRowClick={setOpen} emptyText="No picture was checked yet." toolbarActions={<ChangeLogButton module={module} view="" />}
      />
      {open && <Check key={open.version} record={open} who={who(open)} onClose={() => setOpen(null)} onChanged={changed} />}
      {adding && <AddDialog onClose={() => setAdding(false)} onDone={() => changed(null)} />}
    </Stack>
  );
}
