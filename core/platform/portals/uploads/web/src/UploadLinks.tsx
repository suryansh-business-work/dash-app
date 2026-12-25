/** Links people outside use to send files, without an account: make one, copy it once, see what came, stop it. */
import {
  type DataColumn, DataTable, errorMessage, fileSize, FormCheckboxes, FormDialog, formatDateTime, FormNumber, FormSwitch, FormText, notifyError, notifySuccess, Problem, request, rules,
  SectionHeader, sectionPath, StatusChip, type Tone, useApi, useConfirm, useSchemaForm, y, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { KINDS, libraryApi, nameOf, useLibrary, type Folders, type Names, type UploadLink } from './api.ts';
import { CopyLine, FolderSelect, visibility, VisibilitySelect } from './FormBits.tsx';

const STATUS: Record<UploadLink['status'], { label: string; tone: Tone }> = {
  active: { label: 'Open', tone: 'good' }, full: { label: 'Full', tone: 'info' }, expired: { label: 'Expired', tone: 'neutral' }, revoked: { label: 'Stopped', tone: 'bad' },
};
const LINK = y.object({
  title: rules.text(120).min(2, 'Say what you ask for.'),
  message: rules.text(1000),
  kinds: y.array().min(1, 'Choose at least one type.'),
  maxFiles: rules.whole(1, 100),
  maxMb: rules.whole(1, 200),
  days: rules.whole(1, 90),
  folder: rules.textOrNull(),
  visibility: visibility(),
  askName: y.boolean(),
});

function NewLink({ onClose, onMade }: Readonly<{ onClose: () => void; onMade: (url: string) => void }>) {
  const { org } = useLibrary();
  const folders = useApi<Folders>(libraryApi(org, '/folders'));
  const form = useSchemaForm(LINK, {
    defaultValues: { title: '', message: '', kinds: ['image', 'document'], maxFiles: '10', maxMb: '25', days: '7', folder: '', visibility: 'team', askName: true },
    onSubmit: async (body) => onMade((await request<{ url: string }>(libraryApi(org, '/links'), { method: 'POST', body })).url),
  });
  return (
    <FormDialog
      title="New upload link"
      description="Anyone who has the link can send files until it is full, expired or stopped. They see nothing else."
      submitLabel="Make the link"
      onClose={onClose}
      form={form}
    >
      <FormText name="title" label="What you ask for" required autoFocus placeholder="Photos of the event" />
      <FormCheckboxes name="kinds" label="What may be sent" options={KINDS.map((k) => ({ value: k.value, label: k.many }))} />
      <MoreFields title={t('Limits')}>
        <Stack direction="row" spacing={1}>
          <FormNumber name="maxFiles" label="Files in all" />
          <FormNumber name="maxMb" label="Largest file (MB)" />
          <FormNumber name="days" label="Days it works" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="message" label="Message (optional)" multiline minRows={2} />
          <FolderSelect label="Put the files in" folders={folders.data?.items ?? []} />
          <VisibilitySelect without="public" />
          <FormSwitch name="askName" label="Ask for the sender’s name and email" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

export function UploadLinks({ title }: Readonly<{ title: string }>) {
  const { org } = useLibrary();
  const filesPath = sectionPath(org, 'files');
  const confirm = useConfirm();
  const links = useApi<{ items: UploadLink[]; people: Names }>(libraryApi(org, '/links'));
  const [making, setMaking] = useState(false);
  const [made, setMade] = useState('');
  const stop = async (link: UploadLink) => {
    if (!(await confirm({ title: `Stop “${link.title}”?`, message: 'Nobody can send files through it any more. What came stays in the library.', confirmLabel: 'Stop link', destructive: true }))) return;
    try {
      await request(libraryApi(org, `/links/${link.id}/revoke`), { method: 'POST' });
      notifySuccess('Link stopped.');
      links.reload();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  const columns: DataColumn<UploadLink>[] = [
    { field: 'title', header: 'Asks for', hideable: false },
    { field: 'status', header: 'Status', type: 'enum', options: Object.entries(STATUS).map(([value, s]) => ({ value, label: s.label })), render: (l) => <StatusChip {...STATUS[l.status]} /> },
    { field: 'files', header: 'Files', type: 'number', render: (l) => {
      const text = `${l.files} of ${l.maxFiles} (${fileSize(l.bytes)})`;
      return l.files > 0 ? <Link component={RouterLink} to={`${filesPath}?link=${l.id}`}>{text}</Link> : text;
    } },
    { field: 'lastAt', header: 'Last file', type: 'datetime', render: (l) => (l.lastAt ? formatDateTime(l.lastAt) : 'None yet') },
    { field: 'folderPath', header: 'Folder', value: (l) => l.folderPath ?? 'Top level' },
    { field: 'kinds', header: 'Takes', filterable: false, value: (l) => `${l.kinds.map((k) => KINDS.find((x) => x.value === k)!.many).join(', ')}, up to ${l.maxMb} MB` },
    { field: 'expiresAt', header: 'Works until', type: 'datetime', render: (l) => formatDateTime(l.expiresAt) },
    { field: 'createdBy', header: 'Made by', value: (l) => nameOf(links.data!.people, l.createdBy) },
    { field: 'stop', header: 'Actions', type: 'actions', render: (l) => l.status === 'active' && <Button size="small" color="error" onClick={() => void stop(l)}>Stop</Button> },
  ];
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Ask people outside the organization for files, without giving them an account." actions={<Button variant="contained" onClick={() => setMaking(true)}>New upload link</Button>} />
      {made && (
        <Alert severity="success" onClose={() => setMade('')}>
          <Typography variant="body2">Copy the link now. It is shown only once.</Typography>
          <CopyLine label="Upload link" value={made} />
        </Alert>
      )}
      {links.error && <Problem error={links.error} retry={links.reload} />}
      {links.data && (
        <DataTable<UploadLink>
          tableId="uploads-links"
          ariaLabel="Upload links"
          columns={columns}
          rows={links.data.items}
          getRowId={(l) => l.id}
          defaultSort={{ field: 'expiresAt', dir: 'desc' }}
          savedViews={false}
          emptyText="No upload links yet."
        />
      )}
      {making && <NewLink onClose={() => setMaking(false)} onMade={(url) => { setMaking(false); setMade(url); links.reload(); }} />}
    </Stack>
  );
}
