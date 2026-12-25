/** Database backups: taken now or on a schedule, sent from a computer, downloaded, put back and deleted. */
import { Card, FormCheckboxes, FormDialog, formatDateTime, FormSelect, FormText, notifySuccess, PickedFiles, StatusChip, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { byteText, Loading, Problem, Rows, Stats } from './common.tsx';
import { Backups as ByHand } from './Security.tsx';
import { ask, backupFile, restorePhrase, sendBackup, type Backup, type BackupKind, type Ready } from './serverTools.ts';
import { at, Go, JobCard, Reason, reason, ToolPage, useBackups, WhyDialog } from './ServerTools.tsx';

const KINDS: Record<BackupKind, string> = { scheduled: 'Scheduled', manual: 'By hand', 'before-restore': 'Before a restore', uploaded: 'Sent as a file' };
const ABOUT = 'Every database of the platform in one file, kept on this server outside the databases. Download one now and then: a file on the same server does not help when the server itself is lost.';

export function ServerBackups({ title }: Readonly<{ title: string }>) {
  return <ToolPage title={title} description={ABOUT} without={<ByHand title={title} />}>{(now, reload) => <Live now={now} reloadStore={reload} />}</ToolPage>;
}

type Open = { what: 'take' | 'send' } | { what: 'restore' | 'delete'; backup: Backup };

function Live({ now, reloadStore }: Readonly<{ now: Ready; reloadStore: () => void }>) {
  const { org } = usePortal();
  const list = useBackups();
  const [open, setOpen] = useState<Open | null>(null);
  if (!list.data) return list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  const { backups, job } = list.data;
  const { store, schedule } = now;
  const close = () => setOpen(null);
  const done = () => { close(); list.reload(); reloadStore(); };
  const busy = Boolean(job) || now.locked;
  return (
    <>
      {job && <JobCard job={job} />}
      {!schedule.enabled && <Alert severity="warning" action={<Go to="settings">Settings</Go>}>No backup is made by itself. Switch the schedule on under Settings, tab Backups.</Alert>}
      <Card
        title="On this server"
        action={(
          <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
            <Button variant="outlined" color="inherit" disabled={busy} onClick={() => setOpen({ what: 'send' })}>Send a file</Button>
            <Button variant="contained" disabled={busy} onClick={() => setOpen({ what: 'take' })}>Back up now</Button>
          </Stack>
        )}
      >
        <Stats
          items={[
            ['Backups', store.files, byteText(store.bytes)],
            ['Free on the disk', store.free === null ? '—' : byteText(store.free), store.total === null ? undefined : `of ${byteText(store.total)}`],
            ['Next one', schedule.nextRunAt ? formatDateTime(schedule.nextRunAt) : '—', schedule.enabled ? 'By the schedule' : 'The schedule is off'],
            ['Kept', `${schedule.keepLast} scheduled`, 'Others stay until you delete them'],
          ]}
        />
      </Card>
      <Card title="Backups">
        <Rows
          label="Backups" head={['Started', 'Database', 'How', 'State', 'Holds', 'Size', 'Change']} empty="No backup yet. Make the first one with Back up now."
          rows={backups.map((b) => ({ key: b.id, cells: cells(b, org.slug, busy, setOpen) }))}
        />
      </Card>
      {open?.what === 'take' && <TakeDialog sources={now.databases} onClose={close} onDone={done} />}
      {open?.what === 'send' && <SendDialog sources={now.databases} onClose={close} onDone={done} />}
      {open?.what === 'restore' && <RestoreDialog backup={open.backup} onClose={close} onDone={done} />}
      {open?.what === 'delete' && (
        <WhyDialog
          title="Delete this backup?" danger submitLabel="Delete" done="The backup is deleted."
          description={`The file of ${at(open.backup.startedAt)} (${byteText(open.backup.bytes)}) is removed for good.`}
          run={(why) => ask(org.slug, `backups/${open.backup.id}/delete`, { reason: why })} onClose={close} onDone={done}
        />
      )}
    </>
  );
}

function cells(b: Backup, org: string, busy: boolean, open: (o: Open) => void) {
  const documents = b.databases.reduce((n, d) => n + d.documents, 0);
  const small = (text: string) => <Typography variant="caption" color="text.secondary" component="div" sx={{ overflowWrap: 'anywhere' }}>{text}</Typography>;
  return [
    <div key="s">{at(b.startedAt)}{small([b.by, b.reason].filter(Boolean).join(': '))}</div>,
    b.source,
    <div key="k">{KINDS[b.kind]}{b.name && small(b.name)}</div>,
    <div key="t"><StatusChip label={b.status === 'failed' ? 'Failed' : 'Ready'} tone={b.status === 'failed' ? 'bad' : 'good'} />{b.error && small(b.error)}</div>,
    <div key="h">{b.databases.length === 1 ? b.databases[0]!.name : `${b.databases.length} databases`}{documents > 0 && small(`${documents.toLocaleString()} documents`)}</div>,
    b.file ? byteText(b.bytes) : '—',
    <Stack key="a" direction="row" sx={{ gap: 0.5 }}>
      {b.file && b.status === 'completed' && <Button size="small" color="inherit" disabled={busy} onClick={() => open({ what: 'restore', backup: b })}>Restore</Button>}
      {b.file && <Button size="small" color="inherit" component="a" href={backupFile(org, b.id)} download disabled={busy}>Download</Button>}
      <Button size="small" color="error" disabled={busy} onClick={() => open({ what: 'delete', backup: b })}>Delete</Button>
    </Stack>,
  ];
}

type DialogProps = Readonly<{ sources: string[]; onClose: () => void; onDone: () => void }>;
const options = (names: string[]) => names.map((value) => ({ value, label: value }));
const takeSchema = y.object({ source: y.string().default(''), reason });

function TakeDialog({ sources, onClose, onDone }: DialogProps) {
  const { org } = usePortal();
  const form = useSchemaForm(takeSchema, {
    defaultValues: { source: sources[0]!, reason: '' },
    onSubmit: async (typed) => {
      await ask(org.slug, 'backups', typed);
      notifySuccess('The backup has started.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Back up now" description="Everybody can go on working while it is made." submitLabel="Start" onClose={onClose}>
      <FormSelect name="source" label="Database server" options={options(sources)} />
      <Reason />
    </FormDialog>
  );
}

function SendDialog({ sources, onClose, onDone }: DialogProps) {
  const { org } = usePortal();
  const [file, setFile] = useState<File | null>(null);
  const [missing, setMissing] = useState(false);
  const [share, setShare] = useState<number | null>(null);
  const form = useSchemaForm(takeSchema, {
    defaultValues: { source: sources[0]!, reason: '' },
    onSubmit: async ({ source, reason: why }) => {
      if (!file) return setMissing(true);
      setShare(0);
      try {
        await sendBackup(org.slug, file, source, why, setShare);
      } finally {
        setShare(null);
      }
      notifySuccess('The file is here and can be read. Nothing was put back yet.');
      return onDone();
    },
  });
  return (
    <FormDialog form={form} title="Send a backup file" description="A file downloaded from this page (.archive.gz). It is only looked into and kept; putting it back is a step of its own." submitLabel="Send" onClose={onClose}>
      <PickedFiles
        label="Pick the file" accept=".gz" locked={share !== null} disabled={share !== null} files={file ? [{ id: 1, name: `${file.name} (${byteText(file.size)})`, key: 'here' }] : []}
        onPick={(files) => { setFile(files[0] ?? null); setMissing(false); }} onTakeOff={() => setFile(null)} problem={missing ? 'Pick the file first.' : null}
      />
      {share !== null && <LinearProgress aria-label="Sent" variant="determinate" value={share * 100} />}
      <FormSelect name="source" label="It belongs to" options={options(sources)} />
      <Reason />
    </FormDialog>
  );
}

const restoreSchema = y.object({
  databases: y.array(y.string().defined()).min(1, 'Choose at least one database.').default([]),
  confirm: y.string().trim().default('').test('typed', '', (typed, { parent, createError }) => {
    const phrase = restorePhrase(parent.databases as string[]);
    return typed === phrase || createError({ message: `Type "${phrase}" to confirm.` });
  }),
  reason,
});

function RestoreDialog({ backup, onClose, onDone }: Readonly<{ backup: Backup; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(restoreSchema, {
    defaultValues: { databases: [], confirm: '', reason: '' },
    onSubmit: async (typed) => {
      await ask(org.slug, `backups/${backup.id}/restore`, typed);
      notifySuccess('The restore has started.');
      onDone();
    },
  });
  const chosen = form.watch('databases') as string[];
  return (
    <FormDialog form={form} title={`Restore the backup of ${at(backup.startedAt)}`} submitLabel="Restore" danger onClose={onClose}>
      <Alert severity="warning">Whatever was written in these databases after the backup is lost. Their portals close while it works and open again by themselves. A backup of how things are now is made first.</Alert>
      <FormCheckboxes name="databases" label="Put back" options={options(backup.databases.map((d) => d.name))} />
      {chosen.length > 0 && <FormText name="confirm" label={`Type "${restorePhrase(chosen)}" to confirm`} autoComplete="off" />}
      <Reason />
    </FormDialog>
  );
}
