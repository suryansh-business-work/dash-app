/** Where people name the brand, and the top posts of hashtags. */
import { Form, FormSelect, FormSubmit, FormText, formatValue, SectionHeader, StatusChip, UrlTabs, useApi, usePolling, usePortal, useSchemaForm, withQuery } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Pagination from '@mui/material/Pagination';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { Empty, Loading, networkName, Problem, Status, useRun } from '../common.tsx';
import { hashtagSchema } from '../schemas.ts';
import { accountName, hashtagsPath, lookUp, markMention, mentionsPath, social, when, type Accounts, type Hashtag, type Mention, type Mentions as Page } from './api.ts';

export function Mentions({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Posts and comments where somebody tags or names your accounts, and what is popular under a hashtag." />
      <UrlTabs
        label="Mentions"
        items={[
          { value: 'mentions', label: 'Mentions', content: <MentionList /> },
          { value: 'hashtags', label: 'Hashtags', content: <Hashtags /> },
        ]}
      />
    </Stack>
  );
}

const KINDS: Record<string, string> = { '': 'All', tagged: 'Tagged in a post', mention: 'Named in words' };
const grid = { display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 280px), 1fr))' };

function MentionList() {
  const { org } = usePortal();
  const [kind, setKind] = useState('');
  const [all, setAll] = useState(false);
  const [page, setPage] = useState(1);
  const [busy, run] = useRun();
  const list = useApi<Page>(withQuery(mentionsPath(org.slug), new URLSearchParams({ kind, all: String(all), page: String(page) }).toString()));
  const mark = (m: Mention) => run(() => markMention(org.slug, m.id, !m.done), m.done ? 'Back on the list.' : 'Marked as done.').then(list.reload);
  const d = list.data;
  const can = d?.accounts.some((a) => a.can.mentions);
  return (
    <Stack spacing={2}>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
        <TextField select label="Kind" value={kind} onChange={(e) => { setKind(e.target.value); setPage(1); }} sx={{ minWidth: 220 }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
          {Object.entries(KINDS).map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
        <TextField select label="Show" value={all ? 'all' : 'new'} onChange={(e) => { setAll(e.target.value === 'all'); setPage(1); }} sx={{ minWidth: 220 }}>
          <MenuItem value="new">New ones</MenuItem>
          <MenuItem value="all">Also those marked as done</MenuItem>
        </TextField>
      </Stack>
      {!d && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
      {d && !can && <Alert severity="info">No account looks for mentions yet. Switch on “Mentions and tags” in a Facebook or Threads connection in the Integrations portal.</Alert>}
      {d?.mentions.length === 0 && <Empty>Nothing new. Mentions arrive by themselves.</Empty>}
      <Box sx={grid}>
        {d?.mentions.map((m) => (
          <PostCard key={m.id} post={m} head={<StatusChip label={m.kind === 'tagged' ? 'Tagged you' : 'Named you'} tone="info" />}>
            <Button disabled={busy} onClick={() => mark(m)} aria-label={`${m.done ? 'Put back' : 'Mark done'}: ${m.author}`}>{m.done ? 'Put back' : 'Mark done'}</Button>
          </PostCard>
        ))}
      </Box>
      {d && d.total > d.pageSize && <Pagination count={Math.ceil(d.total / d.pageSize)} page={page} onChange={(_, p) => setPage(p)} aria-label="Pages of mentions" />}
    </Stack>
  );
}

function PostCard({ post: p, head, children }: Readonly<{ post: Mention; head?: ReactNode; children?: ReactNode }>) {
  const figures = [p.likes !== null && `${formatValue(p.likes, 'number')} likes`, p.comments !== null && `${formatValue(p.comments, 'number')} comments`].filter(Boolean).join(' · ');
  return (
    <Paper variant="outlined" sx={{ p: 2, display: 'flex', flexDirection: 'column', gap: 1 }}>
      {p.picture && <Box component="img" src={p.picture} alt="" loading="lazy" referrerPolicy="no-referrer" sx={{ width: '100%', aspectRatio: '4 / 3', objectFit: 'cover', borderRadius: 1 }} />}
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
        {p.author && <Typography sx={{ fontWeight: 600 }}>{p.author}</Typography>}
        {head}
      </Stack>
      <Typography variant="caption" color="text.secondary">{networkName(p.network)} · {when(p.at)}</Typography>
      <Typography variant="body2" sx={{ overflowWrap: 'anywhere', display: '-webkit-box', WebkitLineClamp: 5, WebkitBoxOrient: 'vertical', overflow: 'hidden' }}>{p.text || 'No words'}</Typography>
      {figures && <Typography variant="body2" color="text.secondary">{figures}</Typography>}
      <Stack direction="row" spacing={1} sx={{ mt: 'auto', alignItems: 'center' }}>
        {children}
        {p.url && <Link href={p.url} target="_blank" rel="noopener noreferrer" sx={{ minHeight: 44, display: 'inline-flex', alignItems: 'center' }}>Open the post</Link>}
      </Stack>
    </Paper>
  );
}

function Hashtags() {
  const { org } = usePortal();
  const list = useApi<{ hashtags: Hashtag[] }>(hashtagsPath(org.slug));
  const accounts = useApi<Accounts>(social(org.slug, 'accounts'));
  const asking = list.data?.hashtags.some((h) => h.state === 'asking') ?? false;
  usePolling(list.reload, { intervalMs: 4000, enabled: asking });
  const form = useSchemaForm(hashtagSchema, {
    defaultValues: { tag: '', account: '' },
    onSubmit: async (v) => {
      await lookUp(org.slug, v);
      form.reset({ tag: '', account: v.account });
      list.reload();
    },
  });
  const able = (accounts.data?.accounts ?? []).filter((a) => a.can.hashtags);
  return (
    <Stack spacing={3}>
      <Form form={form} label="Look up a hashtag">
        {accounts.data && able.length === 0 && (
          <Alert severity="info">Looking up hashtags needs a Facebook connection with “Mentions and tags” switched on in the Integrations portal, and an Instagram account linked to its page.</Alert>
        )}
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2} sx={{ alignItems: { sm: 'flex-start' } }}>
          <FormText name="tag" label="Hashtag" hint="Instagram looks up 30 different ones in seven days." />
          {able.length > 1 && <FormSelect name="account" label="With account" none="The first one" options={able.map((a) => ({ value: a.connection, label: accountName(a) }))} />}
          <FormSubmit>Look up</FormSubmit>
        </Stack>
      </Form>
      {!list.data && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
      {list.data?.hashtags.length === 0 && <Empty>No hashtags yet. Look one up to see its most popular posts.</Empty>}
      {list.data?.hashtags.map((h) => (
        <Stack key={h.id} spacing={1.5} component="section" aria-label={`#${h.tag}`}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <Typography variant="h6" component="h2">#{h.tag}</Typography>
            {h.state !== 'ready' && <Status value={h.state === 'asking' ? 'running' : h.state} />}
            <Typography variant="caption" color="text.secondary">{when(h.asked)}</Typography>
          </Stack>
          {h.error && <Alert severity="warning">{h.error}</Alert>}
          {h.state === 'ready' && h.posts.length === 0 && <Empty>No posts were found.</Empty>}
          <Box sx={grid}>{h.posts.map((p, n) => <PostCard key={p.url || n} post={p} />)}</Box>
        </Stack>
      ))}
    </Stack>
  );
}
