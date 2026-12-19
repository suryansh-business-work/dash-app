/** The Shop page section: what stands on the first page of the shop and over its deals, in which order and when. Changes stay here until the page is saved. */
import { Card, Empty, formatDateTime, Loading, Problem, request, SectionHeader, StatusChip, UrlTabs, useApi, useConfirm } from '@dashapp/platform-ui';
import ArrowDownward from '@mui/icons-material/ArrowDownward';
import ArrowUpward from '@mui/icons-material/ArrowUpward';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { act, useShop } from '../common.tsx';
import { WithPlaces } from './fields.tsx';
import { MenuForm } from './MenuForm.tsx';
import { Preview } from './Preview.tsx';
import { SectionDialog } from './SectionDialog.tsx';
import { blank, hiddenBy, KINDS, newId, SOURCES, usual, type PageView, type Section } from './shape.ts';

const PAGES = [{ value: 'home', label: 'First page' }, { value: 'deals', label: 'Deals' }, { value: 'menu', label: 'Menu and footer' }];
const ABOUT: Record<string, string> = {
  home: 'While nothing is arranged, the first page shows the categories, your collections, what is new, what is reduced and what sells best.',
  deals: 'These stand over the list of everything that is reduced.',
};

/** What a section is called in the list. */
const nameOf = (s: Section) => s.title || KINDS[s.kind].label;

type RowProps = Readonly<{ section: Section; first: boolean; last: boolean; onMove: (by: number) => void; onEdit: () => void; onCopy: () => void; onSwitch: () => void; onRemove: () => void }>;
function SectionRow({ section: s, first, last, onMove, onEdit, onCopy, onSwitch, onRemove }: RowProps) {
  const { manager } = useShop();
  const name = nameOf(s);
  const why = hiddenBy(s);
  return (
    <Paper component="li" variant="outlined" aria-label={name} sx={{ p: 1.25, display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
      <Box sx={{ flex: '1 1 180px', minWidth: 0 }}>
        <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{name}</Typography>
        <Typography variant="caption" color="text.secondary">
          {[KINDS[s.kind].label, s.kind === 'products' && SOURCES[s.source], s.items.length > 0 && `${s.items.length} in it`, !why && s.until && `Until ${formatDateTime(s.until)}`].filter(Boolean).join(' · ')}
        </Typography>
      </Box>
      {why && <StatusChip label={why} tone="warn" />}
      {manager && (
        <Stack direction="row" sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
          <IconButton aria-label={`Move ${name} up`} disabled={first} onClick={() => onMove(-1)}><ArrowUpward fontSize="small" /></IconButton>
          <IconButton aria-label={`Move ${name} down`} disabled={last} onClick={() => onMove(1)}><ArrowDownward fontSize="small" /></IconButton>
          <Button color="inherit" aria-label={`Change ${name}`} onClick={onEdit}>Change</Button>
          <Button color="inherit" aria-label={`${s.active ? 'Turn off' : 'Turn on'} ${name}`} onClick={onSwitch}>{s.active ? 'Turn off' : 'Turn on'}</Button>
          <Button color="inherit" aria-label={`Copy ${name}`} onClick={onCopy}>Copy</Button>
          <Button color="error" aria-label={`Delete ${name}`} onClick={onRemove}>Delete</Button>
        </Stack>
      )}
    </Paper>
  );
}

/** Changes nobody saved yet, with the version of the page they began with and the names of what was chosen. */
type Draft = { version: number; sections: Section[]; names: Record<string, string> };
type Drafting = Readonly<{ draft?: Draft; onDraft: (next?: Draft) => void }>;

function Arrange({ of, draft, onDraft, onSaved }: Drafting & Readonly<{ of: PageView; onSaved: (next: PageView) => void }>) {
  const { api, manager } = useShop();
  const confirm = useConfirm();
  const [open, setOpen] = useState<{ section: Section; isNew: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const { version, sections: all, names } = draft ?? of;
  const setDraft = (sections: Section[], chosen: Record<string, string> = {}) => onDraft({ version, sections, names: { ...names, ...chosen } });
  const move = (from: number, by: number) => setDraft(all.toSpliced(from, 1).toSpliced(from + by, 0, all[from]!));
  const put = (next: Section, chosen?: Record<string, string>) => setDraft(all.some((s) => s.id === next.id) ? all.map((s) => (s.id === next.id ? next : s)) : [...all, next], chosen);
  const save = async () => {
    setBusy(true);
    const done = all.length ? 'Shoppers see the new page.' : 'The page shows the usual again.';
    await act(async () => {
      onSaved(await request<PageView>(`${api}/sections/${of.page}`, { method: 'PUT', body: { version, sections: all } }));
      onDraft();
    }, done);
    setBusy(false);
  };
  const discard = async () => {
    if (await confirm({ title: 'Throw the changes away?', message: 'The page stays as shoppers see it now.', confirmLabel: 'Throw them away', destructive: true })) onDraft();
  };
  return (
    <Stack spacing={2}>
      <Card title="Sections" action={manager && <Button variant="outlined" color="inherit" disabled={all.length >= 30} onClick={() => setOpen({ section: blank(), isNew: true })}>Add a section</Button>}>
        <Stack spacing={1.5}>
          <Typography variant="body2" color="text.secondary">{[ABOUT[of.page], of.at && `Last changed ${formatDateTime(of.at)} by ${of.by}.`].filter(Boolean).join(' ')}</Typography>
          {draft && (
            <Alert severity="info" action={(
              <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
                <Button color="inherit" disabled={busy} onClick={() => void discard()}>Throw away</Button>
                <Button variant="contained" color="inherit" disabled={busy} onClick={() => void save()}>Save the page</Button>
              </Stack>
            )}>Shoppers do not see your changes yet.</Alert>
          )}
          {all.length === 0 && <Empty>Nothing is arranged here.</Empty>}
          {all.length === 0 && manager && of.page === 'home' && <Box><Button variant="outlined" color="inherit" onClick={() => setDraft(usual())}>Start with the usual sections</Button></Box>}
          <Box component="ol" aria-label="Sections" sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 1 }}>
            {all.map((s, i) => (
              <SectionRow key={s.id} section={s} first={i === 0} last={i === all.length - 1} onMove={(by) => move(i, by)} onEdit={() => setOpen({ section: s, isNew: false })}
                onSwitch={() => put({ ...s, active: !s.active })} onCopy={() => setDraft(all.toSpliced(i + 1, 0, { ...s, id: newId() }))} onRemove={() => setDraft(all.filter((x) => x !== s))} />
            ))}
          </Box>
        </Stack>
      </Card>
      {all.length > 0 && <Stack component="section" aria-label="Preview" spacing={1}><Typography variant="h2">Preview</Typography><Preview page={of.page} sections={all} /></Stack>}
      {open && (
        <WithPlaces>
          <SectionDialog start={open.section} isNew={open.isNew} names={names} onClose={() => setOpen(null)} onDone={put} />
        </WithPlaces>
      )}
    </Stack>
  );
}

function Page({ page, ...drafting }: Drafting & Readonly<{ page: string }>) {
  const { api } = useShop();
  const { data, error, reload } = useApi<PageView>(`${api}/sections/${page}`);
  const [saved, setSaved] = useState<PageView | null>(null);
  const now = saved ?? data;
  if (now) return <Arrange of={now} onSaved={setSaved} {...drafting} />;
  return error ? <Problem error={error} retry={reload} /> : <Loading />;
}

export function ShopPage({ title }: Readonly<{ title: string }>) {
  // Looking at the other page does not lose them.
  const [drafts, setDrafts] = useState<Record<string, Draft | undefined>>({});
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="What shoppers see first, in your order, and the links on every page. Each section can have its own days." />
      <UrlTabs label="Pages" items={PAGES}>{(page) => (page === 'menu' ? <MenuForm /> : <Page key={page} page={page} draft={drafts[page]} onDraft={(next) => setDrafts((now) => ({ ...now, [page]: next }))} />)}</UrlTabs>
    </Stack>
  );
}
