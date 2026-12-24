/** Stock photos and videos for the media library, through the stock service Integrations has connected. */
import { Form, FormSelect, FormSubmit, FormText, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, useRun } from '../common.tsx';
import { searchStock, type Stock } from '../reels/api.ts';
import { stockSchema } from '../reels/schemas.ts';
import { importFile } from './api.ts';

type Photo = Stock['items'][number];

export function StockDialog({ folder, onClose, onAdded }: Readonly<{ folder: string; onClose: () => void; onAdded: () => void }>) {
  const { org } = usePortal();
  const [found, setFound] = useState<Photo[] | null>(null);
  const [added, setAdded] = useState<string[]>([]);
  const [busy, run] = useRun();
  const form = useSchemaForm(stockSchema, {
    defaultValues: { query: '', kind: 'photos' },
    onSubmit: async (v) => setFound((await searchStock(org.slug, v.query, v.kind)).items),
  });
  const add = async ({ title, source: { url } }: Photo) => {
    const wanted = { url, name: (title || 'Stock file').slice(0, 80), folder, kind: 'photo', tags: ['stock'], altText: title.slice(0, 200) };
    if (await run(() => importFile(org.slug, wanted), 'It is in the library.')) {
      setAdded([...added, url]);
      onAdded();
    }
  };
  return (
    <Dialog open onClose={onClose} maxWidth="md" fullWidth aria-labelledby="stock-title">
      <DialogTitle id="stock-title">Stock photos and videos</DialogTitle>
      <DialogContent>
        <Stack spacing={2} sx={{ pt: 1 }}>
          <Form form={form} label="Stock photos and videos">
            <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
              <FormText name="query" label="Look for" autoFocus />
              <FormSelect name="kind" label="Kind" options={[{ value: 'photos', label: 'Photos' }, { value: 'videos', label: 'Videos' }]} />
              <FormSubmit busyLabel="Looking…">Search</FormSubmit>
            </Stack>
          </Form>
          {found && found.length === 0 && <Empty>Nothing found for that.</Empty>}
          {found && found.length > 0 && (
            <Box component="ul" aria-label="Found" sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 170px), 1fr))' }}>
              {found.map((p) => {
                const name = p.title || 'File without a title';
                const there = added.includes(p.source.url);
                const credit = [p.author, p.license].filter(Boolean).join(' · ') || 'Where it comes from';
                return (
                  <Stack key={p.source.url} component="li" spacing={0.5} sx={{ minWidth: 0 }}>
                    <Box component="img" src={p.source.thumb || p.source.url} alt={name} loading="lazy" sx={{ width: '100%', height: 120, objectFit: 'cover', bgcolor: 'action.hover', borderRadius: 1 }} />
                    <Typography variant="body2" noWrap title={name}>{name}</Typography>
                    <Typography variant="caption" color="text.secondary" noWrap>{p.link ? <Link href={p.link} target="_blank" rel="noreferrer">{credit}</Link> : credit}</Typography>
                    <Button size="small" disabled={busy || there} onClick={() => void add(p)} aria-label={`Add ${name}`}>{there ? 'In the library' : 'Add to the library'}</Button>
                  </Stack>
                );
              })}
            </Box>
          )}
        </Stack>
      </DialogContent>
      <DialogActions><Button onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}
