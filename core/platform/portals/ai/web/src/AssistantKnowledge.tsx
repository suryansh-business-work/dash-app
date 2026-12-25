/** The articles the assistant answers from: written here, with every earlier text kept. */
import {
  DetailDrawer, FormDialog, FormSelect, FormText, SectionHeader, StatusChip, type Tone, useConfirm, useDebounced, useParam, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { assistantPath, deleteArticle, restoreArticle, saveArticle, type Article, type ArticleDetail, type Counts } from './assistantApi.ts';
import { AUDIENCE_HELP, audienceText, choices, Paged, Pick, SEVERAL, useAudiences, Words } from './assistantParts.tsx';
import { articleSchema } from './assistantSchemas.ts';
import { AdminsOnly, count, Loaded, OpenName, Rows, useAct, useIsAdmin, when, type Col } from './common.tsx';

const STATUS: Record<Article['status'], { label: string; tone: Tone }> = {
  published: { label: 'Published', tone: 'good' }, draft: { label: 'Draft', tone: 'neutral' }, archived: { label: 'Archived', tone: 'neutral' },
};
const STATUSES = Object.entries(STATUS).map(([k, s]): [string, string] => [k, s.label]);

function Editor({ article, title, onDone, onClose }: Readonly<{ article: Article | null; title: string; onDone: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const audiences = useAudiences();
  const form = useSchemaForm(articleSchema, {
    defaultValues: article ? { ...article, tags: article.tags.join(', ') } : { title, topic: '', tags: '', status: 'draft', audience: [], body: '', version: 0 },
    onSubmit: async (body) => {
      await saveArticle(org.slug, article && article.id, body);
      onDone();
    },
  });
  return (
    <FormDialog
      title={article ? 'Change the article' : 'New article'} maxWidth="md" onClose={onClose} form={form}
      description="The assistant answers from published articles. Write facts, not orders: what stands here is read as information."
    >
      <FormText name="title" label="Title" />
      <FormSelect name="status" label="Status" options={choices(STATUSES)} />
      <FormText name="body" label="Text" multiline minRows={12} />
      <MoreFields title={t('Topic and audience')}>
        <Stack spacing={2.5}>
          <FormText name="topic" label="Topic" hint="For example Leave, Prices or Delivery." />
          <FormText name="tags" label="Other words people use for it" hint="Separated by commas." />
          <FormSelect name="audience" label="Who may read it" options={choices(audiences)} hint={AUDIENCE_HELP} slotProps={SEVERAL} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function ArticleDrawer({ id, onEdit, onChanged, onClose }: Readonly<{ id: string; onEdit: (a: Article) => void; onChanged: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const act = useAct();
  const confirm = useConfirm();
  return (
    <DetailDrawer open onClose={onClose} title="Article" width="md">
      <Loaded<ArticleDetail> path={assistantPath(org.slug, `articles/${encodeURIComponent(id)}`)}>
        {({ article: a, versions }, reload) => {
          const restore = async (version: number) => {
            if (await act(() => restoreArticle(org.slug, a.id, version), 'The earlier text is back.')) {
              reload();
              onChanged();
            }
          };
          const remove = async () => {
            const yes = await confirm({ title: `Delete ${a.title}?`, message: 'The article and its earlier texts are gone for good.', confirmLabel: 'Delete', destructive: true });
            if (yes && await act(() => deleteArticle(org.slug, a.id), 'Deleted.')) {
              onChanged();
              onClose();
            }
          };
          return (
            <Stack spacing={2}>
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                <Typography variant="h2" component="h3" sx={{ flexGrow: 1 }}>{a.title}</Typography>
                <StatusChip label={STATUS[a.status].label} tone={STATUS[a.status].tone} />
                <Button size="small" variant="outlined" color="inherit" onClick={() => onEdit(a)}>Change</Button>
                {a.status === 'archived' && <Button size="small" color="error" onClick={() => void remove()}>Delete</Button>}
              </Stack>
              <Typography variant="caption" color="text.secondary">{[a.topic, audienceText(a.audience), `Used in ${count(a.used)} answers`, `${a.by}, ${when(a.updatedAt)}`].filter(Boolean).join(' · ')}</Typography>
              <Words>{a.body}</Words>
              <Typography variant="h3">Earlier texts</Typography>
              <Rows
                label="Earlier texts" rows={versions} id={(v) => v.id} empty="This is the first text."
                cols={[
                  { head: 'Version', num: true, cell: (v) => v.version },
                  { head: 'Title', cell: (v) => v.title },
                  { head: 'Text', maxWidth: 320, cell: (v) => v.body.slice(0, 160) },
                  { head: 'By', cell: (v) => `${v.by}, ${when(v.at)}` },
                  { head: '', cell: (v) => <Button size="small" color="inherit" onClick={() => void restore(v.version)}>Bring back</Button> },
                ]}
              />
            </Stack>
          );
        }}
      </Loaded>
    </DetailDrawer>
  );
}

function Articles() {
  const [status, setStatus] = useState('');
  const [q, setQ] = useState('');
  const asked = useDebounced(q, 300);
  const [open, setOpen] = useParam('article');
  const [draft, setDraft] = useParam('draft');
  const [editing, setEditing] = useState<Article | null>(null);
  const [tick, setTick] = useState(0);
  const changed = () => setTick((n) => n + 1);
  const closeEditor = () => {
    setEditing(null);
    setDraft(null);
  };
  const cols: Col<Article>[] = [
    { head: 'Title', cell: (a) => <OpenName name={a.title} hint={a.topic} onOpen={() => setOpen(a.id)} /> },
    { head: 'Status', cell: (a) => <StatusChip label={STATUS[a.status].label} tone={STATUS[a.status].tone} /> },
    { head: 'For', cell: (a) => audienceText(a.audience) },
    { head: 'Used', num: true, cell: (a) => count(a.used) },
    { head: 'Changed', cell: (a) => when(a.updatedAt) },
  ];
  return (
    <>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Pick label="Status" value={status} onChange={setStatus} options={STATUSES} all="Every status" />
        <TextField label="Search" value={q} onChange={(e) => setQ(e.target.value)} />
        <Button variant="contained" onClick={() => setDraft('')}>New article</Button>
      </Stack>
      <Paged<Article, Counts> key={tick} part="articles" values={{ status, q: asked }}>
        {(page) => (
          <>
            <Typography variant="caption" color="text.secondary">{STATUSES.map(([k, l]) => `${l}: ${count(page.counts[k])}`).join(' · ')}</Typography>
            <Rows label="Articles" rows={page.items} cols={cols} id={(a) => a.id} empty="No articles here. Write down what people ask most." />
          </>
        )}
      </Paged>
      {open && <ArticleDrawer key={`${open}${tick}`} id={open} onEdit={setEditing} onChanged={changed} onClose={() => setOpen(null)} />}
      {(editing !== null || draft !== null) && <Editor article={editing} title={draft ?? ''} onClose={closeEditor} onDone={() => { closeEditor(); changed(); }} />}
    </>
  );
}

export function AssistantKnowledge({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What the assistant knows about your business. People only get answers from articles they may read." />
      {useIsAdmin() ? <Articles /> : <AdminsOnly what="the articles as a list" />}
    </Stack>
  );
}
