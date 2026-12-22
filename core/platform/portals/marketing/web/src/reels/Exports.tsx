/** Ask for the video file of a reel, and follow the jobs. The file is made by a renderer that reads the jobs; until one does, they wait. */
import { Form, FormSelect, FormSubmit, formatDateTime, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Empty, Status } from '../common.tsx';
import { exportsPath, startExport, type Job, type Reel } from './api.ts';
import { exportSchema } from './schemas.ts';

const FORMATS = [{ value: 'mp4', label: 'MP4 video' }, { value: 'webm', label: 'WebM video' }];
const SIZES = [{ value: '1080p', label: '1080p, full size' }, { value: '720p', label: '720p, lighter' }];

export function Exports({ reel, locked, reload }: Readonly<{ reel: Reel; locked: boolean; reload: () => void }>) {
  const { org } = usePortal();
  const jobs = useApi<{ items: Job[] }>(exportsPath(org.slug, reel.id));
  const form = useSchemaForm(exportSchema, {
    defaultValues: { format: 'mp4', resolution: '1080p' },
    onSubmit: async (v) => {
      await startExport(org.slug, reel.id, v.format, v.resolution);
      jobs.reload();
      reload();
    },
  });
  const items = jobs.data?.items ?? [];
  return (
    <Stack spacing={2}>
      <Alert severity="info">Exporting adds a job to the queue. The video file is made by a renderer outside this page; when it has finished, the file shows here.</Alert>
      {locked && <Alert severity="warning">Save the timeline first: the export is of the saved version.</Alert>}
      <Form form={form} label="Export">
        <FormSelect name="format" label="File type" options={FORMATS} />
        <FormSelect name="resolution" label="Size" options={SIZES} />
        <div><FormSubmit disabled={locked} busyLabel="Queuing…">Export</FormSubmit></div>
      </Form>
      {items.length === 0 && <Empty>No exports yet.</Empty>}
      <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }} aria-label="Exports">
        {items.map((j) => (
          <Stack component="li" key={j.id} direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <Status value={j.status} />
            <Typography variant="body2">{j.format.toUpperCase()} {j.resolution}, version {j.versionNumber}, {formatDateTime(j.createdAt)}</Typography>
            {j.status === 'rendering' && <Typography variant="caption">{j.progress}%</Typography>}
            {j.fileUrl && <Link href={j.fileUrl} target="_blank" rel="noreferrer">Download</Link>}
            {j.error && <Typography variant="caption" color="error">{j.error}</Typography>}
          </Stack>
        ))}
      </Stack>
    </Stack>
  );
}
