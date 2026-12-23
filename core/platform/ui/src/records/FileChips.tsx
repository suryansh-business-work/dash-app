import InsertDriveFile from '@mui/icons-material/InsertDriveFileOutlined';
import PictureAsPdf from '@mui/icons-material/PictureAsPdfOutlined';
import Avatar from '@mui/material/Avatar';
import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import { fileUrl } from '../api.ts';
import { formatBytes } from '../format.ts';
import type { FileValue } from '../types.ts';
import { Gallery } from './Gallery.tsx';

const stop = (event: { stopPropagation: () => void }) => event.stopPropagation();

export const isImage = (file: FileValue) => file.mime.startsWith('image/');

/** A small picture of the file: the image itself, or an icon by type. */
export function FileThumb({ file, org, size = 24 }: Readonly<{ file: FileValue; org: string | null; size?: number }>) {
  if (org && isImage(file)) {
    return <Avatar variant="rounded" src={fileUrl(org, file.id)} alt="" sx={{ width: size, height: size }} />;
  }
  const Icon = file.mime === 'application/pdf' ? PictureAsPdf : InsertDriveFile;
  return <Avatar variant="rounded" sx={{ width: size, height: size, bgcolor: 'action.hover', color: 'text.secondary' }}><Icon sx={{ fontSize: size * 0.7 }} /></Avatar>;
}

type Props = Readonly<{ files: readonly FileValue[]; org: string | null; onDelete?: (file: FileValue) => void }>;

/** Files as chips with a thumbnail. Each opens (images, PDFs) or downloads the file; `onDelete` adds a remove button. Several photos also open in a gallery. */
export function FileChips({ files, org, onDelete }: Props) {
  const photos = files.filter(isImage);
  return (
    <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5, minWidth: 0 }}>
      {files.map((file) => {
        const label = `${file.name} (${formatBytes(file.size)})`;
        const link = org ? { component: 'a' as const, href: fileUrl(org, file.id), target: '_blank', rel: 'noopener noreferrer', clickable: true } : {};
        return (
          <Chip
            key={file.id} variant="outlined" label={file.name} title={label} avatar={<FileThumb file={file} org={org} />}
            onClick={stop} onDelete={onDelete ? () => onDelete(file) : undefined}
            aria-label={label}
            sx={{ maxWidth: 260 }}
            {...link}
          />
        );
      })}
      {org && !onDelete && photos.length > 1 && <Gallery photos={photos} org={org} />}
    </Stack>
  );
}
