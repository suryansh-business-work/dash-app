/** The reel studio: the reels of the organization, and the studio that opens on one of them. */
import { SectionHeader, useApi, useDebounced, useParam, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { num, str } from '../api.ts';
import { Empty, Loading, networkName, Problem, Status } from '../common.tsx';
import { allResultsPath, listPath, type AllResults, type Reel } from './api.ts';
import { clock } from './model.ts';
import { MakeWithAi } from './MakeWithAi.tsx';
import { NewReelDialog } from './ReelDialogs.tsx';
import { Studio } from './Studio.tsx';

const STATUSES = [['draft', 'Draft'], ['ready', 'Ready'], ['exported', 'Exported'], ['archived', 'Archived']] as const;
type Dialog = 'new' | 'ai' | null;

export function Reels({ title }: Readonly<{ title: string }>) {
  const [id, setId] = useParam('reel');
  return id ? <Studio id={id} onClose={() => setId(null)} onOpen={setId} /> : <ReelList title={title} open={setId} />;
}

function ReelList({ title, open }: Readonly<{ title: string; open: (id: string) => void }>) {
  const { org } = usePortal();
  const [q, setQ] = useState('');
  const [status, setStatus] = useState('');
  const [tab, setTab] = useState<'reels' | 'results'>('reels');
  const [dialog, setDialog] = useState<Dialog>(null);
  const words = useDebounced(q, 300);
  const list = useApi<{ items: Reel[]; total: number }>(tab === 'reels' ? listPath(org.slug, words, status) : null);
  const results = useApi<AllResults>(tab === 'results' ? allResultsPath(org.slug) : null);
  const begun = (id: string) => {
    setDialog(null);
    open(id);
  };
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Make short videos: a timeline of clips, text and subtitles, with media from your library, AI help, a check before posting and export."
        actions={<Stack direction="row" spacing={1}><Button onClick={() => setDialog('ai')}>Make with AI</Button><Button variant="contained" onClick={() => setDialog('new')}>New reel</Button></Stack>}
      />
      <Tabs value={tab} onChange={(_, v: 'reels' | 'results') => setTab(v)} aria-label="Reel studio views">
        <Tab value="reels" label="Reels" />
        <Tab value="results" label="Results" />
      </Tabs>
      {tab === 'reels' && (
        <>
          <Stack direction="row" spacing={2}>
            <TextField size="small" label="Search reels" value={q} onChange={(e) => setQ(e.target.value)} />
            <TextField size="small" select label="Status" value={status} onChange={(e) => setStatus(e.target.value)} sx={{ minWidth: 160 }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
              <MenuItem value="">All</MenuItem>
              {STATUSES.map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
            </TextField>
          </Stack>
          {list.loading && !list.data && <Loading />}
          {list.error && !list.data && <Problem error={list.error} retry={list.reload} />}
          {list.data && list.data.items.length === 0 && <Empty>No reels yet. Press New reel, or Make with AI.</Empty>}
          {list.data && list.data.items.length > 0 && (
            <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(240px, 1fr))' }}>
              {list.data.items.map((r) => <ReelCard key={r.id} reel={r} open={open} />)}
            </Box>
          )}
        </>
      )}
      {tab === 'results' && <AllReelResults state={results} />}
      {dialog === 'new' && <NewReelDialog onClose={() => setDialog(null)} onDone={begun} />}
      {dialog === 'ai' && <MakeWithAi onClose={() => setDialog(null)} onDone={begun} />}
    </Stack>
  );
}

function ReelCard({ reel, open }: Readonly<{ reel: Reel; open: (id: string) => void }>) {
  const v = reel.values;
  const name = str(v.name);
  const variants = reel.variants ?? 0;
  return (
    <Paper variant="outlined" sx={{ p: 1.5 }}>
      <Typography variant="subtitle2">{name}</Typography>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', my: 0.5 }}>
        <Status value={v.status} />
        <Typography variant="caption" color="text.secondary">{str(v.aspect)} · {clock(num(v.durationMs) ?? 0)} · {networkName(v.platform)}</Typography>
      </Stack>
      {(variants > 0 || Boolean(v.variantOf)) && <Typography variant="caption" color="text.secondary" sx={{ display: 'block' }}>{v.variantOf ? 'A variant' : `${variants} variant${variants === 1 ? '' : 's'}`}</Typography>}
      <Button size="small" aria-label={`Open ${name}`} onClick={() => open(reel.id)}>Open</Button>
    </Paper>
  );
}

function AllReelResults({ state }: Readonly<{ state: ReturnType<typeof useApi<AllResults>> }>) {
  const { data, error, loading, reload } = state;
  if (loading && !data) return <Loading />;
  if (error && !data) return <Problem error={error} retry={reload} />;
  if (!data || data.count === 0) return <Empty>No reel is linked to a post yet. Link a posted reel in its studio to see how it did.</Empty>;
  return (
    <Stack spacing={1}>
      <Typography variant="body2">{data.count} reels with a post: {data.total.views} views, {data.total.likes} likes, {data.total.comments} comments, {data.total.shares} shares.</Typography>
      {data.reels.map((r) => (
        <Paper key={r.id} variant="outlined" sx={{ p: 1.5 }}>
          <Typography variant="subtitle2">{r.name}</Typography>
          <Typography variant="caption" color="text.secondary">
            {networkName(r.platform)} · {r.metrics.views} views · {r.metrics.likes} likes · {r.metrics.comments} comments · {r.metrics.shares} shares · {r.metrics.rate === null ? 'no views yet' : `${r.metrics.rate}% engagement`}
          </Typography>
        </Paper>
      ))}
    </Stack>
  );
}
