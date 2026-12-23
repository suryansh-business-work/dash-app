/** Every saved version of a reel, with a way back to one, and the variants it has or came from. */
import { formatDateTime, usePortal, useConfirm } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Empty, networkName, useRun } from '../common.tsx';
import { restoreVersion, type Detail, type Saved } from './api.ts';
import { clock } from './model.ts';

const ORIGINS: Record<string, string> = { save: 'Saved', 'ai-create': 'Planned by AI', 'chat-edit': 'AI edit', voice: 'Subtitles', restore: 'Went back', duplicate: 'Copied' };

export function History({ detail, locked, onSaved, onOpen }: Readonly<{ detail: Detail; locked: boolean; onSaved: (s: Saved) => void; onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [busy, run] = useRun();
  const back = async (v: Detail['versions'][number]) => {
    if (!(await confirm({ title: `Go back to version ${v.number}?`, message: 'It becomes a new version. The ones after it stay in the list.', confirmLabel: 'Go back' }))) return;
    await run(async () => onSaved(await restoreVersion(org.slug, detail.reel.id, v.id)), 'Went back.');
  };
  return (
    <Stack spacing={3}>
      <Stack spacing={1}>
        <Typography variant="h2">Versions</Typography>
        {locked && <Typography variant="body2" color="text.secondary">Save or undo your changes before going back to a version.</Typography>}
        {detail.versions.length === 0 && <Empty>No versions yet.</Empty>}
        <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }} aria-label="Versions">
          {detail.versions.map((v) => (
            <Stack component="li" key={v.id} direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
              <Typography variant="body2" sx={{ flexGrow: 1 }}>
                Version {v.number}: {ORIGINS[v.origin] ?? v.origin}{v.note ? `, ${v.note}` : ''}, {clock(v.durationMs)} long, {formatDateTime(v.at)}
              </Typography>
              <Button size="small" disabled={locked || busy} onClick={() => void back(v)} aria-label={`Go back to version ${v.number}`}>Go back to it</Button>
            </Stack>
          ))}
        </Stack>
      </Stack>
      <Stack spacing={1}>
        <Typography variant="h2">Variants</Typography>
        {detail.variants.length === 0 && <Empty>This reel has no variants. Use Make a variant to copy it for another shape or network.</Empty>}
        <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }} aria-label="Variants">
          {detail.variants.map((v) => (
            <Stack component="li" key={v.id} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Typography variant="body2" sx={{ flexGrow: 1 }}>{v.name}, {v.aspect}, {networkName(v.platform)}</Typography>
              <Button size="small" onClick={() => onOpen(v.id)}>Open</Button>
            </Stack>
          ))}
        </Stack>
      </Stack>
    </Stack>
  );
}
