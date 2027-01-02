/** The studio of one reel: the live preview, the timeline, and beside them the panels for media, the clip, the voiceover, AI,
 *  checks, results, export and history. The timeline is changed here and saved as a version; undo and redo go back and forth
 *  between saves. Panels that work on the saved reel ask for a save first. */
import { notifyWarning, request, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useMemo, useState } from 'react';
import { num, str } from '../api.ts';
import { Loading, Problem, Status, useRun } from '../common.tsx';
import { detailPath, saveMeta, saveTimeline, type Detail, type Reel, type Saved, type Source, type Timeline } from './api.ts';
import { Checks, ResultsPanel } from './Review.tsx';
import { Exports } from './Exports.tsx';
import { History } from './History.tsx';
import { Inspector } from './Inspector.tsx';
import { addSource, addText, changeClip, findClip, lengthOf, removeClip, split } from './model.ts';
import { Preview } from './Preview.tsx';
import { Assistant } from './Assistant.tsx';
import { RenameDialog, VariantDialog } from './ReelDialogs.tsx';
import { useShortcuts } from './shortcuts.ts';
import { Sources } from './Sources.tsx';
import { TimelineEditor } from './TimelineEditor.tsx';
import { Voice } from './Voice.tsx';

const TABS = ['Sources', 'Clip', 'Voice', 'AI', 'Checks', 'Results', 'Export', 'History'] as const;
type Tab = (typeof TABS)[number];
const STATUSES = [['draft', 'Draft'], ['ready', 'Ready'], ['exported', 'Exported'], ['archived', 'Archived']] as const;

export function Studio({ id, onClose, onOpen }: Readonly<{ id: string; onClose: () => void; onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const detail = useApi<Detail>(detailPath(org.slug, id));
  const [reel, setReel] = useState<Reel | null>(null);
  const [saved, setSaved] = useState<Timeline | null>(null);
  const [tl, setTl] = useState<Timeline | null>(null);
  const [past, setPast] = useState<Timeline[]>([]);
  const [future, setFuture] = useState<Timeline[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [time, setTime] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [tab, setTab] = useState<Tab>('Sources');
  const [dialog, setDialog] = useState<'rename' | 'variant' | null>(null);
  const [busy, run] = useRun();
  const keys = useShortcuts();

  const first = detail.data;
  useEffect(() => {
    if (first && tl === null) {
      setReel(first.reel);
      setSaved(first.timeline);
      setTl(first.timeline);
    }
  }, [first, tl]);
  const length = tl ? lengthOf(tl) : 0;
  useEffect(() => {
    if (!playing) return undefined;
    const tick = setInterval(() => setTime((t) => Math.min(t + 100, length)), 100);
    return () => clearInterval(tick);
  }, [playing, length]);
  useEffect(() => {
    if (playing && time >= length) setPlaying(false);
  }, [playing, time, length]);
  const dirty = useMemo(() => tl !== null && saved !== null && JSON.stringify(tl) !== JSON.stringify(saved), [tl, saved]);

  if (detail.error && !first) return <Problem error={detail.error} retry={detail.reload} />;
  if (!first || !tl || !reel || !saved) return <Loading />;

  const adopt = (s: Saved) => {
    setReel(s.reel);
    setSaved(s.timeline);
    setTl(s.timeline);
    setPast([]);
    setFuture([]);
    detail.reload();
  };
  const reread = () => run(async () => adopt(await request<Detail>(detailPath(org.slug, id))));
  const change = (next: Timeline) => {
    setPast([...past, tl]);
    setFuture([]);
    setTl(next);
  };
  const undo = () => {
    setFuture([tl, ...future]);
    setTl(past[past.length - 1]!);
    setPast(past.slice(0, -1));
  };
  const redo = () => {
    setPast([...past, tl]);
    setTl(future[0]!);
    setFuture(future.slice(1));
  };
  const pick = (next: { timeline: Timeline; id: string }) => {
    change(next.timeline);
    setSelected(next.id);
    setTab('Clip');
  };
  const cut = () => {
    const made = selected ? split(tl, selected, time) : { timeline: tl, id: null };
    if (made.id === null) notifyWarning('Select a clip and put the playhead inside it to cut it.');
    else change(made.timeline);
  };
  const play = () => {
    if (time >= length) setTime(0);
    setPlaying(!playing);
  };
  const version = num(reel.values.revision) ?? 0;
  const save = () => run(async () => adopt(await saveTimeline(org.slug, id, tl, version, '')), 'Saved.');
  const setStatus = (status: string) => run(async () => setReel((await saveMeta(org.slug, id, { status })).reel));
  const clip = findClip(tl, selected)?.clip ?? null;
  const name = str(reel.values.name);
  const variant = (to: string) => {
    setDialog(null);
    onOpen(to);
  };
  const remove = () => {
    change(removeClip(tl, clip!.id));
    setSelected(null);
  };
  keys.current = {
    play,
    split: cut,
    save: () => {
      if (dirty && !busy) void save();
    },
    undo: () => {
      if (past.length > 0) undo();
    },
    redo: () => {
      if (future.length > 0) redo();
    },
    remove: () => {
      if (clip) remove();
    },
  };

  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap', rowGap: 1 }}>
        <Button onClick={onClose}>All reels</Button>
        <Typography variant="h1" sx={{ fontSize: '1.5rem', flexGrow: 1 }}>{name}</Typography>
        <Status value={reel.values.status} />
        <Typography variant="caption" color="text.secondary">Version {version}</Typography>
        <TextField size="small" select label="Status" value={str(reel.values.status)} onChange={(e) => void setStatus(e.target.value)} sx={{ minWidth: 130 }}>
          {STATUSES.map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
        <Button onClick={() => setDialog('rename')}>Rename</Button>
        <Button onClick={() => setDialog('variant')}>Make a variant</Button>
        <Button onClick={undo} disabled={past.length === 0}>Undo</Button>
        <Button onClick={redo} disabled={future.length === 0}>Redo</Button>
        <Button variant="contained" onClick={() => void save()} disabled={!dirty || busy}>Save</Button>
      </Stack>
      {first.parent && <Alert severity="info" action={<Button color="inherit" size="small" onClick={() => onOpen(first.parent!.id)}>Open</Button>}>A variant of {first.parent.name}.</Alert>}
      {dirty && <Alert severity="warning">You have changes that are not saved. Save them before asking AI, checking, exporting or going back to a version.</Alert>}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: 'minmax(280px, 380px) 1fr' }, alignItems: 'start' }}>
        <Preview timeline={tl} time={time} playing={playing} />
        <Box>
          <Tabs value={tab} onChange={(_, v: Tab) => setTab(v)} variant="scrollable" aria-label="Studio panels">
            {TABS.map((t) => <Tab key={t} value={t} label={t} />)}
          </Tabs>
          <Box sx={{ pt: 2 }}>
            {tab === 'Sources' && <Sources reelId={reel.id} onAdd={(s: Source) => pick(addSource(tl, s))} />}
            {tab === 'Clip' && <Inspector key={JSON.stringify(clip)} clip={clip} onApply={(patch) => change(changeClip(tl, clip!.id, patch))} />}
            {tab === 'Voice' && <Voice reel={reel} timeline={tl} locked={dirty} onSaved={adopt} />}
            {tab === 'AI' && <Assistant reel={reel} locked={dirty} onSaved={adopt} onPlanned={() => void reread()} />}
            {tab === 'Checks' && <Checks reel={reel} locked={dirty} onSelect={(c) => { setSelected(c); setTab('Clip'); }} />}
            {tab === 'Results' && <ResultsPanel reel={reel} onSaved={(r) => { setReel(r); detail.reload(); }} />}
            {tab === 'Export' && <Exports reel={reel} locked={dirty} reload={detail.reload} />}
            {tab === 'History' && <History detail={first} locked={dirty} onSaved={adopt} onOpen={onOpen} />}
          </Box>
        </Box>
      </Box>
      <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', rowGap: 1 }}>
        <Button variant="outlined" onClick={play}>{playing ? 'Pause' : 'Play'}</Button>
        <Button onClick={() => pick(addText(tl, 'Your words', time))}>Add text</Button>
        <Button onClick={cut}>Split at playhead</Button>
        <Button color="error" disabled={!clip} onClick={remove}>Delete clip</Button>
        <Typography variant="caption" color="text.secondary" sx={{ alignSelf: 'center' }}>Keys: Space plays, S splits, Delete removes the clip, Ctrl+S saves, Ctrl+Z undoes, Ctrl+Y redoes.</Typography>
      </Stack>
      <TimelineEditor
        timeline={tl} time={time} selected={selected}
        onSelect={(c) => { setSelected(c); if (c) setTab('Clip'); }} onSeek={setTime}
        onLive={setTl} onDragEnd={(began) => { if (began !== tl) { setPast([...past, began]); setFuture([]); } }} onNudge={change}
      />
      {dialog === 'rename' && <RenameDialog reel={reel} onClose={() => setDialog(null)} onDone={(r) => { setReel(r); setDialog(null); }} />}
      {dialog === 'variant' && <VariantDialog reel={reel} onClose={() => setDialog(null)} onDone={variant} />}
    </Stack>
  );
}
