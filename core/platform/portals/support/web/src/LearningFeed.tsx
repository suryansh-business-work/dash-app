/**
 * The learning videos of the public help page: a search, the topics, "saved" for what this browser kept, and a card
 * for each video that plays it and lets a visitor like, save, rate, share and comment. A visitor is a random key this
 * browser keeps; the server never sees an address. `?learning=<id>` (a shared link) puts that video first.
 */
import { errorMessage, Form, FormSubmit, FormText, Empty, Loading, Problem, request, useApi, useDebounced, useSchemaForm, withQuery } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Card from '@mui/material/Card';
import CardContent from '@mui/material/CardContent';
import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import type { Chapter, Progress } from './api.ts';
import type { Heard } from './Heard.tsx';
import { commentSchema } from './schemas.ts';
import { WatchPlayer } from './WatchPlayer.tsx';

export type Item = {
  id: string; title: string; description: string | null; topic: string | null; topicLabel: string; language: string; durationSec: number;
  videoUrl: string | null; thumbnail: string | null; vertical: boolean | null; subtitles: string[];
  /** The name of the language the video is in, and the other languages it is heard in. */
  languageLabel: string; audioVersions: Heard[];
  /** Jump points of the video, and how far this visitor got. */
  chapters: Chapter[]; progress: Progress | null;
  views: number; likes: number; comments: number; helpful: number; notHelpful: number; liked: boolean; saved: boolean; rating: boolean | null;
};
type Rules = { comments: boolean; share: boolean; save: boolean; rating: boolean };
type Feed = { items: Item[]; total: number; hasMore: boolean; topics: Array<{ value: string; label: string }>; rules: Rules };
type Line = { id: string; author: string; text: string; at: string; mine: boolean };

const KEY = 'support-visitor';
/** The key this browser keeps to be told apart from other visitors: 32 random letters and digits. */
export function visitorKey(): string {
  const kept = localStorage.getItem(KEY);
  if (kept) return kept;
  const made = Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('');
  localStorage.setItem(KEY, made);
  return made;
}

const TAP = { minHeight: 44 };

export function minutes(seconds: number): string {
  return seconds >= 60 ? `${Math.floor(seconds / 60)} min ${seconds % 60 ? `${seconds % 60} s` : ''}`.trim() : `${seconds} s`;
}

export function LearningFeed({ base }: Readonly<{ base: string }>) {
  const [q, setQ] = useState('');
  const [topic, setTopic] = useState('');
  const [saved, setSaved] = useState(false);
  const search = useDebounced(q);
  const where = { q: search, topic, ...(saved ? { saved: '1' } : {}) };
  const topics = useApi<Feed>(withQuery(`${base}/learnings`, new URLSearchParams({ visitor: visitorKey(), pageSize: '1' }).toString()));
  return (
    <Stack spacing={1.5}>
      <TextField label="Search the videos" value={q} onChange={(e) => setQ(e.target.value)} size="small" fullWidth />
      {topics.data && (
        <Stack direction="row" spacing={1} role="group" aria-label="Topics" sx={{ flexWrap: 'wrap', gap: 1 }}>
          {[{ value: '', label: 'All' }, ...topics.data.topics].map((t) => (
            <Chip key={t.value} label={t.label} variant={t.value === topic ? 'filled' : 'outlined'} aria-pressed={t.value === topic} onClick={() => setTopic(t.value)} sx={TAP} />
          ))}
          {topics.data.rules.save && <Chip label="Saved" variant={saved ? 'filled' : 'outlined'} aria-pressed={saved} onClick={() => setSaved(!saved)} sx={TAP} />}
        </Stack>
      )}
      {topics.error ? <Problem error={topics.error} retry={topics.reload} /> : topics.data && <Videos key={JSON.stringify(where)} base={base} where={where} rules={topics.data.rules} />}
    </Stack>
  );
}

/** One search's videos, a page at a time. */
function Videos({ base, where, rules }: Readonly<{ base: string; where: Record<string, string>; rules: Rules }>) {
  const asked = useRef(new URLSearchParams(window.location.search)).current;
  const focus = asked.get('learning') ?? '';
  const [page, setPage] = useState(1);
  const [more, setMore] = useState<Item[]>([]);
  const [last, setLast] = useState<boolean | null>(null);
  const [trouble, setTrouble] = useState<string | null>(null);
  const first = useApi<Feed>(withQuery(`${base}/learnings`, new URLSearchParams({ visitor: visitorKey(), ...where, ...(focus ? { focus, ref: asked.get('ref') ?? '' } : {}) }).toString()));
  const loadMore = async () => {
    setTrouble(null);
    try {
      const next = await request<Feed>(withQuery(`${base}/learnings`, new URLSearchParams({ visitor: visitorKey(), ...where, page: String(page + 1) }).toString()));
      setMore((all) => [...all, ...next.items.filter((i) => i.id !== focus)]);
      setPage(page + 1);
      setLast(next.hasMore);
    } catch (failure) {
      setTrouble(errorMessage(failure));
    }
  };
  if (first.error) return <Problem error={first.error} retry={first.reload} />;
  if (!first.data) return <Loading />;
  const items = [...first.data.items, ...more];
  const hasMore = last ?? first.data.hasMore;
  return (
    <Stack spacing={2}>
      {items.length === 0 && <Empty>{where.saved ? 'You have not saved any video yet.' : 'No videos match.'}</Empty>}
      {items.map((item) => <VideoCard key={item.id} base={base} item={item} rules={rules} />)}
      {trouble && <Alert severity="error">{trouble}</Alert>}
      {hasMore && <Box><Button variant="outlined" color="inherit" onClick={() => void loadMore()} sx={TAP}>Show more videos</Button></Box>}
    </Stack>
  );
}

function VideoCard({ base, item: start, rules }: Readonly<{ base: string; item: Item; rules: Rules }>) {
  const [item, setItem] = useState(start);
  const [trouble, setTrouble] = useState<string | null>(null);
  const [talk, setTalk] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const played = useRef(false);
  const at = `${base}/learnings/${encodeURIComponent(item.id)}`;
  const visitor = visitorKey();
  const post = async <T,>(path: string, body: object = {}): Promise<T | null> => {
    setTrouble(null);
    try {
      return await request<T>(`${at}/${path}`, { method: 'POST', body: { visitor, ...body } });
    } catch (failure) {
      setTrouble(errorMessage(failure));
      return null;
    }
  };
  const press = async (kind: 'like' | 'save') => {
    const done = await post<{ on: boolean; count: number }>(kind);
    if (done) setItem(kind === 'like' ? { ...item, liked: done.on, likes: done.count } : { ...item, saved: done.on });
  };
  const rate = async (helpful: boolean) => {
    const said = item.rating === helpful ? null : helpful;
    const done = await post<{ rating: boolean | null; helpful: number; notHelpful: number }>('rate', { helpful: said });
    if (done) setItem({ ...item, rating: done.rating, helpful: done.helpful, notHelpful: done.notHelpful });
  };
  const share = async () => {
    const done = await post<{ path: string }>('share');
    if (!done) return;
    await navigator.clipboard.writeText(`${window.location.origin}${done.path}`);
    setNote('The link is copied.');
  };
  /** Keeps where the visitor is, so that the video starts there next time. It is not worth a message when it fails. */
  const keep = (positionSec: number, done: boolean) => {
    request(`${at}/progress`, { method: 'POST', body: { visitor, positionSec, ...(done ? { done } : {}) } }).catch(() => undefined);
  };
  const play = (completed: boolean) => {
    if (played.current && !completed) return;
    played.current = true;
    void post('play', { completed });
  };
  return (
    <Card variant="outlined" component="article" aria-label={item.title}>
      <CardContent>
        <Stack spacing={1.5}>
          <Box>
            <Typography variant="h6" component="h2">{item.title}</Typography>
            <Typography variant="caption" color="text.secondary">{[item.topicLabel, minutes(item.durationSec)].filter(Boolean).join(' · ')}</Typography>
          </Box>
          {item.videoUrl && (
            <WatchPlayer
              title={item.title}
              src={item.videoUrl}
              label={item.languageLabel}
              poster={item.thumbnail ?? undefined}
              versions={item.audioVersions}
              tracks={item.subtitles.map((l) => ({ key: l, language: l, src: `${at}/subtitles/${encodeURIComponent(l)}` }))}
              chapters={item.chapters}
              resumeAt={item.progress?.resumeSec}
              vertical={item.vertical}
              onPlay={() => play(false)}
              onMove={(positionSec, ended) => {
                if (ended) play(true);
                keep(positionSec, ended);
              }}
            />
          )}
          {item.description && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{item.description}</Typography>}
          <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
            <Button size="small" variant={item.liked ? 'contained' : 'outlined'} color="inherit" aria-pressed={item.liked} onClick={() => void press('like')} sx={TAP}>Like · {item.likes}</Button>
            {rules.save && <Button size="small" variant={item.saved ? 'contained' : 'outlined'} color="inherit" aria-pressed={item.saved} onClick={() => void press('save')} sx={TAP}>{item.saved ? 'Saved' : 'Save'}</Button>}
            {rules.rating && (
              <>
                <Button size="small" variant={item.rating === true ? 'contained' : 'outlined'} color="inherit" aria-pressed={item.rating === true} onClick={() => void rate(true)} sx={TAP}>Helpful · {item.helpful}</Button>
                <Button size="small" variant={item.rating === false ? 'contained' : 'outlined'} color="inherit" aria-pressed={item.rating === false} onClick={() => void rate(false)} sx={TAP}>Not helpful · {item.notHelpful}</Button>
              </>
            )}
            {rules.share && <Button size="small" variant="outlined" color="inherit" onClick={() => void share()} sx={TAP}>Share</Button>}
            {rules.comments && <Button size="small" variant="outlined" color="inherit" aria-expanded={talk} onClick={() => setTalk(!talk)} sx={TAP}>Comments · {item.comments}</Button>}
          </Stack>
          {note && <Alert severity="success" onClose={() => setNote(null)}>{note}</Alert>}
          {trouble && <Alert severity="error">{trouble}</Alert>}
          {talk && <Comments at={at} visitor={visitor} count={item.comments} onCount={(n) => setItem((now) => ({ ...now, comments: n }))} />}
        </Stack>
      </CardContent>
    </Card>
  );
}

function Comments({ at, visitor, count, onCount }: Readonly<{ at: string; visitor: string; count: number; onCount: (n: number) => void }>) {
  const list = useApi<{ items: Line[] }>(withQuery(`${at}/comments`, new URLSearchParams({ visitor }).toString()));
  const [trouble, setTrouble] = useState<string | null>(null);
  const form = useSchemaForm(commentSchema, {
    defaultValues: { name: '', text: '' },
    onSubmit: async (values) => {
      await request(`${at}/comments`, { method: 'POST', body: { visitor, ...values } });
      form.reset();
      list.reload();
      onCount(count + 1);
    },
  });
  const take = async (line: Line) => {
    setTrouble(null);
    try {
      await request(withQuery(`${at}/comments/${encodeURIComponent(line.id)}`, new URLSearchParams({ visitor }).toString()), { method: 'DELETE' });
      list.reload();
      onCount(Math.max(0, count - 1));
    } catch (failure) {
      setTrouble(errorMessage(failure));
    }
  };
  return (
    <Stack spacing={1.5} aria-label="Comments" role="region">
      {list.error ? <Problem error={list.error} retry={list.reload} /> : !list.data ? <Loading /> : list.data.items.length === 0 ? <Empty>No comments yet.</Empty> : (
        <Stack component="ul" spacing={1} sx={{ listStyle: 'none', m: 0, p: 0 }}>
          {list.data.items.map((c) => (
            <Box component="li" key={c.id}>
              <Typography variant="body2"><strong>{c.author}</strong>: {c.text}</Typography>
              {c.mine && <Button size="small" color="inherit" onClick={() => void take(c)} sx={TAP}>Delete my comment</Button>}
            </Box>
          ))}
        </Stack>
      )}
      {trouble && <Alert severity="error">{trouble}</Alert>}
      <Form form={form} label="Add a comment" spacing={1}>
        <FormText name="name" label="Your name (optional)" size="small" />
        <FormText name="text" label="Your comment" size="small" multiline minRows={2} />
        <Box><FormSubmit busyLabel="Sending…">Send comment</FormSubmit></Box>
      </Form>
    </Stack>
  );
}
