/** The platform team's record of the app's versions: where the files are, what is new, and the oldest version that may still record. */
import {
  Card, type DataColumn, DataTable, errorMessage, fileSize, FormDialog, FormNumber, FormRows, FormSelect, FormSwitch, FormText, msg, notifyError, notifySuccess, numberText, rules, SectionHeader,
  StatusChip, t, useApi, useConfirm, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { deleteRelease, saveRelease, type Release, type ReleaseFile, type ReleaseInput } from './api.ts';
import { Loaded, moment } from './common.tsx';
import { ARCH, SYSTEMS, versionOrder } from './systems.ts';

const VERSION = /^\d{1,6}\.\d{1,6}\.\d{1,6}$/;
const version = () => y.string().trim().matches(VERSION, { message: msg('Use a version like 1.4.0'), excludeEmptyString: true }).default('');
const FILE = y.object({
  platform: y.string().required(msg('Choose a system')), arch: y.string().required(msg('Choose a processor')), name: rules.text(200).required(),
  url: rules.url().required().matches(/^https:/, { message: msg('Use an https:// address'), excludeEmptyString: true }),
  size: rules.whole(0, 100_000_000_000), sha256: y.string().trim().lowercase().matches(/^[0-9a-f]{64}$/, { message: msg('Use the 64 characters of a SHA-256'), excludeEmptyString: true }).default(''),
});
export const RELEASE = y.object({
  version: version().required(),
  minimumVersion: version().test('order', msg('It cannot be newer than this version'), (least, { parent }) => !least || versionOrder(least, parent.version) <= 0),
  notes: rules.text(4000), published: y.boolean().defined(),
  files: y.array(FILE).defined().max(12).when('published', { is: true, then: (list) => list.min(1, msg('Add at least one file before you publish')) }),
});
const newFile = () => ({ platform: 'win32', arch: 'x64', name: '', url: '', size: '', sha256: '' });

function ReleaseDialog({ release, onClose, onDone }: Readonly<{ release: Release | null; onClose: () => void; onDone: () => void }>) {
  const confirm = useConfirm();
  // A release the build left on the server is not a record: saving it writes one for the same version, which then takes its place.
  const own = release && !release.auto ? release : null;
  const { version: number, minimumVersion, notes, published, files } = release ?? { version: '', minimumVersion: '', notes: '', published: false, files: [] as ReleaseFile[] };
  const form = useSchemaForm(RELEASE, {
    defaultValues: { version: number, minimumVersion, notes, published, files },
    onSubmit: async (values) => { await saveRelease(own?.id ?? null, values as ReleaseInput); notifySuccess(t('Saved.')); onDone(); },
  });
  const remove = async () => {
    if (!await confirm({ title: t('Delete version {{version}}?', { version: number }), message: t('It disappears from the downloads of every organization. Apps that have it keep working.'), confirmLabel: t('Delete'), destructive: true })) return;
    try {
      await deleteRelease(own!.id);
      onDone();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <FormDialog title={release ? t('Version {{version}}', { version: number }) : t('New version')} form={form} onClose={onClose} maxWidth="md">
      {release?.auto && <Alert severity="info">{t('The build put these files on the server, so the version is published by itself. Saving it here writes a version of your own that takes its place: add notes, ask for a minimum version, or take it back.')}</Alert>}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { sm: '1fr 1fr' } }}>
        <FormText name="version" label={t('Version')} required />
        <FormText name="minimumVersion" label={t('Oldest version that may record')} hint={t('Older apps have to update first. Empty: all may.')} />
      </Box>
      <FormText name="notes" label={t('What is new')} multiline minRows={3} />
      <FormRows name="files" label={t('File')} addLabel={t('Add a file')} newRow={newFile} max={12}>
        {(nameOf) => (
          <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { sm: '1fr 1fr' } }}>
            <FormSelect name={nameOf('platform')} label={t('System')} options={Object.entries(SYSTEMS).map(([value, label]) => ({ value, label }))} />
            <FormSelect name={nameOf('arch')} label={t('Processor')} options={Object.entries(ARCH).map(([value, label]) => ({ value, label: t(label) }))} />
            <FormText name={nameOf('name')} label={t('File name')} />
            <FormText name={nameOf('url')} label={t('Address')} placeholder="https://" />
            <FormNumber name={nameOf('size')} label={t('Size in bytes')} />
            <FormText name={nameOf('sha256')} label={t('SHA-256')} hint={t('Optional. The app checks the file with it.')} />
          </Box>
        )}
      </FormRows>
      <FormSwitch name="published" label={t('Published')} hint={t('Every organization sees it, and the apps offer the update.')} />
      {own && <Box><Button color="error" onClick={() => void remove()}>{t('Delete this version')}</Button></Box>}
    </FormDialog>
  );
}

export function Releases({ title }: Readonly<{ title: string }>) {
  const state = useApi<{ releases: Release[] }>('/api/releases');
  // null: closed; 'new': a new one.
  const [open, setOpen] = useState<Release | 'new' | null>(null);
  const columns: DataColumn<Release>[] = [
    { field: 'version', header: t('Version'), hideable: false },
    { field: 'published', header: t('Status'), value: (r) => (r.published ? t('Published') : t('Draft')), render: (r) => <StatusChip tone={r.published ? 'good' : 'neutral'} label={r.published ? t('Published') : t('Draft')} /> },
    { field: 'publishedAt', header: t('Since'), type: 'number', filterable: false, render: (r) => moment(r.publishedAt), exportValue: (r) => moment(r.publishedAt) },
    { field: 'minimumVersion', header: t('Oldest that may record'), value: (r) => r.minimumVersion || '—' },
    { field: 'files', header: t('Files'), type: 'number', align: 'right', value: (r) => r.files.length, render: (r) => numberText(r.files.length) },
    { field: 'size', header: t('Size'), align: 'right', filterable: false, value: (r) => fileSize(r.files.reduce((sum, f) => sum + f.size, 0)) },
    { field: 'notes', header: t('What is new'), minWidth: 220, render: (r) => r.notes.split('\n')[0] },
  ];
  const done = () => { setOpen(null); state.reload(); };
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description={t('Versions of the desktop app, for every organization on the platform. Only the platform team sees this page.')}
        actions={<Button variant="contained" color="inherit" onClick={() => setOpen('new')}>{t('New version')}</Button>}
      />
      <Loaded state={state}>{({ releases }) => (
        <Card>
          <DataTable
            tableId="tracker-releases" ariaLabel={t('Versions')} columns={columns} rows={releases} getRowId={(r) => r.id} rowLabel={(r) => r.version} onRowClick={setOpen}
            emptyText={t('No version yet. Add the first one with its files.')}
          />
        </Card>
      )}</Loaded>
      {open && <ReleaseDialog release={open === 'new' ? null : open} onClose={() => setOpen(null)} onDone={done} />}
    </Stack>
  );
}
