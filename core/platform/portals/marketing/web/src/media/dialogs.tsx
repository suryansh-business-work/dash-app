/** The forms of the media library: a folder, a file's words, where files go, and a file from the web. */
import { ApiError, FormAutocomplete, FormDialog, FormSelect, FormText, notifySuccess, usePortal, useSchemaForm, type PortalRecord, MoreFields, t } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { list, str, updateRecord } from '../api.ts';
import { plural, useModule } from '../common.tsx';
import { fileSchema, folderSchema, importSchema, placeInSchema } from '../schemas.ts';
import { importFile, join, makeFolder, moveFiles, moveFolder, type Folder } from './api.ts';

type Close = Readonly<{ onClose: () => void }>;
type Tags = Readonly<{ tags: string[] }>;

const Where = ({ folders, label = 'Folder' }: Readonly<{ folders: Folder[]; label?: string }>) => (
  <FormSelect name="folder" label={label} none="Top of the library" options={folders.map((f) => ({ value: f.path, label: f.path }))} />
);
const TagsField = ({ tags }: Tags) => (
  <FormAutocomplete name="tags" label="Tags" multiple freeSolo options={tags.map((t) => ({ value: t, label: t }))} hint="Pick one, or type a new one and press Enter." />
);
const AltText = () => <FormText name="altText" label="What it shows" hint="Screen readers say this, and posts can take it as their alt text." multiline />;

/** What a file can be for; a video is one by itself. */
function useKinds() {
  const options = useModule('media').fields.find((f) => f.key === 'kind')!.options!;
  return options.filter((o) => o.value !== 'video');
}

/** A new folder, or one that gets another name or place. */
export function FolderDialog({ folders, folder, inside, onClose, onDone }: Close & Readonly<{ folders: Folder[]; folder?: Folder; inside: string; onDone: (path: string) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(folderSchema, {
    defaultValues: { name: folder?.name ?? '', folder: folder?.parent ?? inside },
    onSubmit: async ({ name, folder: parent }) => {
      const path = join(parent, name);
      // The server speaks of the whole path; here its last part is what was typed.
      const named = ({ status, message, fields }: ApiError) => {
        throw new ApiError(status, message, fields.path ? { name: fields.path } : fields);
      };
      await (folder ? moveFolder(org.slug, folder.path, path) : makeFolder(org.slug, path)).catch(named);
      onDone(path);
    },
  });
  const others = folders.filter((f) => !folder || (f.path !== folder.path && !f.path.startsWith(`${folder.path}/`)));
  return (
    <FormDialog title={folder ? `Change ${folder.name}` : 'New folder'} submitLabel={folder ? 'Save' : 'Make folder'} onClose={onClose} form={form}>
      <FormText name="name" label="Name" autoFocus />
      <Where folders={others} label="Inside" />
    </FormDialog>
  );
}

export function FileDialog({ file, folders, tags, onClose, onDone }: Close & Tags & Readonly<{ file: PortalRecord; folders: Folder[]; onDone: () => void }>) {
  const { org } = usePortal();
  const v = file.values;
  const video = v.kind === 'video';
  const kinds = useKinds();
  const form = useSchemaForm(fileSchema, {
    defaultValues: { name: str(v.name), kind: str(v.kind), address: str(v.address), folder: str(v.folder), tags: list(v.tags), altText: str(v.altText) },
    onSubmit: async ({ address, ...values }) => {
      await updateRecord(org.slug, 'media', file, video ? { ...values, address } : values);
      notifySuccess('Saved.');
      onDone();
    },
  });
  return (
    <FormDialog title="Change file" onClose={onClose} form={form}>
      <FormText name="name" label="Name" />
      {video ? <FormText name="address" label="Video address" hint="The address of the file itself." /> : <FormSelect name="kind" label="For" options={kinds} />}
      <Where folders={folders} />
      <TagsField tags={tags} />
      <AltText />
    </FormDialog>
  );
}

export function MoveDialog({ ids, folders, onClose, onDone }: Close & Readonly<{ ids: string[]; folders: Folder[]; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(placeInSchema, {
    defaultValues: { folder: '' },
    onSubmit: async ({ folder }) => {
      const { moved } = await moveFiles(org.slug, ids, folder);
      notifySuccess(`${plural(moved, 'file', 'files')} moved.`);
      onDone();
    },
  });
  return (
    <FormDialog title={`Move ${plural(ids.length, 'file', 'files')}`} submitLabel="Move" onClose={onClose} form={form}>
      <Where folders={folders} label="To" />
    </FormDialog>
  );
}

export function ImportDialog({ folders, folder, tags, onClose, onDone }: Close & Tags & Readonly<{ folders: Folder[]; folder: string; onDone: () => void }>) {
  const { org } = usePortal();
  const kinds = useKinds();
  const form = useSchemaForm(importSchema, {
    defaultValues: { url: '', name: '', folder, kind: 'photo', tags: [] as string[], altText: '' },
    onSubmit: async (v) => {
      const { file } = await importFile(org.slug, v);
      notifySuccess(`${str(file.values.name)} is in the library.`);
      onDone();
    },
  });
  return (
    <FormDialog
      title="Import from the web"
      description="A picture or PDF of up to 10 MB is copied into the library. A video stays where it is and is kept by its address. Use only files you have the right to."
      submitLabel="Import"
      busyLabel="Fetching…"
      onClose={onClose}
      form={form}
    >
      <FormText name="url" label="Address of the file" placeholder="https://" autoFocus />
      <FormSelect name="kind" label="For" options={kinds} />
      <MoreFields title={t('Details')}>
        <Stack spacing={2.5}>
          <FormText name="name" label="Name" hint="Empty takes the file's own name." />
          <Where folders={folders} />
          <TagsField tags={tags} />
          <AltText />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
