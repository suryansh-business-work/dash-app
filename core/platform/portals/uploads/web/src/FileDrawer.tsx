/** Everything about one file: a preview, its facts, where it is used, older versions, copies, history and what can be done. */
import {
  DetailDrawer, errorMessage, fileSize, FormDialog, formatDateTime, FormText, KeyValues, Loading, notifyError, notifySuccess, PanelSection, Problem, request,
  rules, StatusChip, useApi, useConfirm, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import {
  contentUrl, fileApi, kindLabel, LIBRARY, libraryApi, listName, nameOf, openUrl, portalName, sidesOf, useLibrary, visibilityLabel, type DriveCopy, type FileDetail, type Folders,
} from './api.ts';
import { CopyLine, DaysField, FolderSelect, publicDays, ReasonDialog, visibility, VisibilitySelect } from './FormBits.tsx';
import { ImageEditor } from './ImageEditor.tsx';
import { canEdit } from './images.ts';
import { send, toLibrary } from './sender.ts';

const ACTIONS: Record<string, string> = {
  uploaded: 'Uploaded', imported: 'Imported from a link', received: 'Received through an upload link', renamed: 'Renamed', moved: 'Moved',
  visibility: 'Who can see it changed', noted: 'Note changed', replaced: 'Replaced', edited: 'Edited with the picture tools',
  'version-restored': 'Older version brought back', downloaded: 'Downloaded', deleted: 'Deleted', restored: 'Restored', linked: 'Linked to a record',
  unlinked: 'Taken off a record', opened: 'Opened', 'public-until': 'The public link works until', 'public-address': 'The public link got a new address',
  'public-ended': 'The public link ended; the team still sees the file',
};

function Preview({ file }: Readonly<{ file: FileDetail }>) {
  const { org, session } = useLibrary();
  const [broken, setBroken] = useState(false);
  const url = contentUrl(org, file);
  const fail = () => setBroken(true);
  const fits = { maxWidth: '100%', maxHeight: 360, borderRadius: 1 };
  if (broken) return <Alert severity="info">{file.portal === LIBRARY ? 'It cannot be shown here. Download it to open it.' : `It cannot be shown here. Open it in ${portalName(session, file.portal)}.`}</Alert>;
  if (file.kind === 'image') return <Box component="img" src={openUrl(org, file)} alt={file.name} onError={fail} sx={fits} />;
  if (file.kind === 'video') return <Box component="video" controls preload="metadata" src={url} aria-label={file.name} onError={fail} sx={fits} />;
  if (file.kind === 'audio') return <Box component="audio" controls preload="metadata" src={url} aria-label={file.name} onError={fail} sx={{ width: '100%' }} />;
  return <Typography variant="body2" color="text.secondary">{file.previews ? 'Open it to read it.' : 'This type of file has no preview. Download it to open it.'}</Typography>;
}

function ChangeDialog({ file, folders, onClose, onDone }: Readonly<{ file: FileDetail; folders: Folders; onClose: () => void; onDone: () => void }>) {
  const { org } = useLibrary();
  // An open link keeps its day unless another one is typed.
  const until = file.visibility === 'public' && file.publicUntil;
  const schema = y.object({ name: rules.text().required('Enter a name.'), folder: rules.textOrNull(), visibility: visibility(), note: rules.textOrNull(), publicDays: publicDays(Boolean(until)) });
  const form = useSchemaForm(schema, {
    defaultValues: { name: file.name, folder: file.folder ?? '', visibility: file.visibility, note: file.note ?? '', publicDays: file.visibility === 'public' ? '' : '30' },
    onSubmit: async (body) => {
      await request(fileApi(org, file.id), { method: 'PUT', body });
      notifySuccess('File saved.');
      onDone();
    },
  });
  return (
    <FormDialog title="Change this file" onClose={onClose} form={form}>
      <FormText name="name" label="Name" hint="The ending (.pdf, .jpg) always stays." required autoFocus />
      <FolderSelect folders={folders.items} />
      <VisibilitySelect />
      {form.watch('visibility') === 'public' && <DaysField name="publicDays" hint={until ? `It works until ${formatDateTime(until)}. Enter days from today to change that.` : 'From today. After that only the team sees the file.'} />}
      <FormText name="note" label="Note" multiline minRows={2} slotProps={{ htmlInput: { maxLength: 500 } }} />
    </FormDialog>
  );
}

type BodyProps = Readonly<{ file: FileDetail; folders: Folders; onChanged: () => void; onGone: () => void; onOpen: (id: string) => void }>;

function Actions({ file, folders, onChanged, onGone }: BodyProps) {
  const { org, admin, session } = useLibrary();
  const [open, setOpen] = useState<'change' | 'picture' | 'delete' | 'purge' | null>(null);
  const [sending, setSending] = useState<number | null>(null);
  const picker = useRef<HTMLInputElement>(null);
  const url = contentUrl(org, file);
  const close = () => setOpen(null);
  const done = () => {
    close();
    onChanged();
  };
  const replace = async (chosen: File) => {
    setSending(0);
    try {
      await send(chosen, toLibrary(org, { name: chosen.name, size: chosen.size, replace: file.id }), { onProgress: setSending });
      notifySuccess('Replaced. The old one is kept as an older version.');
      onChanged();
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setSending(null);
    }
  };
  const restore = async () => {
    try {
      await request(fileApi(org, file.id, '/restore'), { method: 'POST' });
      notifySuccess('File restored.');
      onGone();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  const away = async (path: string, reason: string, said: string) => {
    await request(fileApi(org, file.id, path), { method: 'POST', body: { reason } });
    notifySuccess(said);
    onGone();
  };

  if (file.deletedAt) {
    return (
      <Stack direction="row" spacing={1}>
        {file.canChange && <Button variant="contained" onClick={() => void restore()}>Restore</Button>}
        {admin && <Button color="error" onClick={() => setOpen('purge')}>Delete for good</Button>}
        {open === 'purge' && <ReasonDialog title="Delete this file for good?" description="It and its older versions are gone. This cannot be undone." submitLabel="Delete for good" onClose={close} onSubmit={(reason) => away('/purge', reason, 'File deleted for good.')} />}
      </Stack>
    );
  }
  return (
    <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
      {file.previews && <Button variant="outlined" color="inherit" href={openUrl(org, file)} target="_blank" rel="noopener">Open</Button>}
      {file.portal === LIBRARY
        ? <Button variant="outlined" color="inherit" href={`${url}?download=1`}>Download</Button>
        : <Button variant="outlined" color="inherit" href={session.apps.find((a) => a.id === file.portal)?.url ?? url} target="_blank" rel="noopener">Open {portalName(session, file.portal)}</Button>}
      {file.canChange && (
        <>
          <Button variant="outlined" color="inherit" onClick={() => setOpen('change')}>Rename, move, share</Button>
          <Button variant="outlined" color="inherit" disabled={sending !== null} onClick={() => picker.current!.click()}>{sending === null ? 'Replace' : `Sending ${Math.round(sending * 100)}%`}</Button>
          {canEdit(file.mime) && <Button variant="outlined" color="inherit" onClick={() => setOpen('picture')}>Edit picture</Button>}
          <Button color="error" onClick={() => setOpen('delete')}>Delete</Button>
          <input ref={picker} type="file" hidden aria-label="New file" onChange={(e) => { const chosen = e.target.files![0]; e.target.value = ''; if (chosen) void replace(chosen); }} />
        </>
      )}
      {open === 'change' && <ChangeDialog file={file} folders={folders} onClose={close} onDone={done} />}
      {open === 'picture' && <ImageEditor file={file} onClose={close} onSaved={done} />}
      {open === 'delete' && <ReasonDialog title="Move this file to the trash?" description="It can be restored until the trash is emptied." submitLabel="Delete" onClose={close} onSubmit={(reason) => away('/delete', reason, 'File moved to the trash.')} />}
    </Stack>
  );
}

/** Its copy in Google Drive, or why there is none yet. */
function DriveLine({ copy }: Readonly<{ copy: DriveCopy }>) {
  return (
    <Box sx={{ mt: 1 }}>
      {copy.link && <Typography variant="body2"><Link href={copy.link} target="_blank" rel="noopener">Copy in Google Drive</Link>{copy.at && `, ${formatDateTime(copy.at)}`}{!copy.current && '. It is of an older version; the newest one follows.'}</Typography>}
      {copy.error && <Alert severity="warning">Not copied to Google Drive: {copy.error} It is tried again by itself.</Alert>}
    </Box>
  );
}

function Body(props: BodyProps) {
  const { file, onChanged, onOpen } = props;
  const { org, session } = useLibrary();
  const confirm = useConfirm();
  const who = (email: string) => nameOf(file.people, email);
  const own = file.portal === LIBRARY;
  const bringBack = async (n: number) => {
    if (!(await confirm({ title: `Bring version ${n} back?`, message: 'It becomes the newest version. What is there now is kept as an older one.', confirmLabel: 'Bring back' }))) return;
    try {
      await request(fileApi(org, file.id, `/versions/${n}/restore`), { method: 'POST' });
      notifySuccess(`Version ${n} is back.`);
      onChanged();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  const newAddress = async () => {
    if (!(await confirm({ title: 'Give the public link a new address?', message: 'The address people have now stops at once.', confirmLabel: 'New address', destructive: true }))) return;
    try {
      await request(fileApi(org, file.id), { method: 'PUT', body: { newAddress: true } });
      notifySuccess('The public link has a new address.');
      onChanged();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  const used: [string, string][] = own
    ? [['Kept in', file.folderPath ?? 'Library, not in a folder'], ['Who can see it', visibilityLabel(file.visibility)]]
    : [['Portal', portalName(session, file.portal)], ['List', file.module ? listName(file.module) : 'Not linked to a record yet'], ['Field', file.field ?? ''], ['Record', file.record ?? '']];
  return (
    <Stack spacing={2}>
      <Preview key={file.version} file={file} />
      {file.deletedAt && <Alert severity="warning">Deleted by {who(file.deletedBy ?? '')} on {formatDateTime(file.deletedAt)}. Reason: {file.deleteReason}</Alert>}
      <Actions {...props} />
      <PanelSection title="Details">
        <KeyValues
          items={[
            ['Type', `${kindLabel(file.kind)} (${file.mime})`], ['Size', fileSize(file.size)], ['Width and height', sidesOf(file)],
            ['Uploaded by', file.sender ? `${file.sender}, through a link of ${who(file.owner)}` : who(file.owner)],
            [own ? 'Uploaded' : 'First seen', formatDateTime(file.createdAt)], ['Last change', formatDateTime(file.updatedAt)],
            ...(own ? [['Downloads', String(file.downloads)], ['Note', file.note ?? '']] as [string, string][] : []),
          ]}
        />
      </PanelSection>
      <PanelSection title="Where it is used">
        <KeyValues items={used} />
        {file.drive && <DriveLine copy={file.drive} />}
        {file.publicUrl && (
          <>
            <CopyLine label="Public link" value={file.publicUrl} helperText={`Anyone with this link can open the file until ${formatDateTime(file.publicUntil!)}. Opened ${file.publicOpens} ${file.publicOpens === 1 ? 'time' : 'times'}.`} />
            {file.canChange && <Button size="small" onClick={() => void newAddress()}>New address</Button>}
          </>
        )}
        {file.copies.length > 0 && (
          <Box sx={{ mt: 1 }}>
            <Typography variant="body2">The same file is also here:</Typography>
            {file.copies.map((c) => <Link key={c.id} component="button" type="button" onClick={() => onOpen(c.id)} sx={{ display: 'block' }}>{c.name} ({portalName(session, c.portal)})</Link>)}
          </Box>
        )}
      </PanelSection>
      {file.versions.length > 0 && (
        <PanelSection title="Older versions">
          {file.versions.map((v) => (
            <Stack key={v.n} direction="row" spacing={1} sx={{ alignItems: 'center', py: 0.5 }}>
              <Typography variant="body2" sx={{ flexGrow: 1 }}>Version {v.n}: {fileSize(v.size)}, {who(v.by)}, {formatDateTime(v.at)}</Typography>
              <Button size="small" color="inherit" href={fileApi(org, file.id, `/content?v=${v.n}&open=1`)} target="_blank" rel="noopener">Open version {v.n}</Button>
              {file.canChange && !file.deletedAt && <Button size="small" onClick={() => void bringBack(v.n)}>Bring back version {v.n}</Button>}
            </Stack>
          ))}
        </PanelSection>
      )}
      <PanelSection title="History">
        <Stack component="ul" spacing={1} sx={{ pl: 2, m: 0 }}>
          {file.history.map((h, i) => (
            <li key={`${h.at}-${i}`}>
              <Typography variant="body2">{ACTIONS[h.action] ?? h.action}{h.detail && `: ${h.detail}`}</Typography>
              <Typography variant="caption" color="text.secondary">{who(h.by)}, {formatDateTime(h.at)}{h.reason && `. Reason: ${h.reason}`}</Typography>
            </li>
          ))}
        </Stack>
      </PanelSection>
    </Stack>
  );
}

/** The drawer of file `id`. `onChanged` reloads the list behind it; a deleted or restored file closes it. */
export function FileDrawer({ id, onClose, onOpen, onChanged }: Readonly<{ id: string; onClose: () => void; onOpen: (id: string) => void; onChanged: () => void }>) {
  const { org, session } = useLibrary();
  const file = useApi<FileDetail>(fileApi(org, id));
  const folders = useApi<Folders>(libraryApi(org, '/folders'));
  const error = file.error ?? folders.error;
  const shown = file.data?.id === id && folders.data ? { file: file.data, folders: folders.data } : null;
  return (
    <DetailDrawer
      open
      onClose={onClose}
      title={shown?.file.name ?? 'File'}
      subtitle={shown && <StatusChip label={portalName(session, shown.file.portal)} tone={shown.file.portal === LIBRARY ? 'info' : 'neutral'} />}
      width={720}
    >
      {error && <Problem error={error} retry={() => { file.reload(); folders.reload(); }} />}
      {!error && !shown && <Loading />}
      {!error && shown && <Body {...shown} onOpen={onOpen} onChanged={() => { file.reload(); onChanged(); }} onGone={() => { onChanged(); onClose(); }} />}
    </DetailDrawer>
  );
}
