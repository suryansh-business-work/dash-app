/**
 * The audience: every lead as a contact a bulk send can
 * reach. Tabs: Leads (stats, quick chips, the advanced filter with a live count and AI filter, the table with a bulk
 * bar over ticked rows or "all matching", Clean data, a contact drawer with overview, AI insight and edit), Lists
 * (by hand, saved filters, AI suggestions), Bulk sends and Safety.
 */
import {
  cleanFilter, COUNTRY_DIALS, describeFilterTree, downloadBlob, emptyFilter, FilterBuilder, type FilterFieldDef, type FilterTree, FormDialog, FormField, FormSelect, FormText,
  notifyError, notifySuccess, ScrollBox, SectionHeader, sectionPath, Stat, StatusChip, UrlTabs, useApi, useConfirm, useLiveCount, usePortal, useSchemaForm, useDiscardGuard,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Chip from '@mui/material/Chip';
import Drawer from '@mui/material/Drawer';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TablePagination from '@mui/material/TablePagination';
import TableRow from '@mui/material/TableRow';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useMemo, useState } from 'react';
import TableSortLabel from '@mui/material/TableSortLabel';
import { Link, useSearchParams } from 'react-router-dom';
import { Empty, Loading, Problem } from '../../common.tsx';
import {
  aiFilter, aiLists, askInsight, bulkDelete, bulkEdit, cleanData, countAudience, deleteList, exportAudience, facetsPath, insightPath, listsPath, saveList, startTagging,
  statsPath, tablePage, type AudienceList, type AudiencePage as Page, type AudienceRow, type AudienceStats, type Facets, type InsightAnswer,
  type Selector, type Suggestion,
} from './api.ts';
import { listSchema } from '../../schemas.ts';
import { LeadEditor } from '../LeadEditor.tsx';
import { BulkEditDialog, changedText } from './BulkEditDialog.tsx';
import { BulkSends, NewSend, SafetyPanel } from './BulkSends.tsx';

/** The quick chips: one rule each. */
export const QUICK: Array<{ key: string; label: string; rule: FilterTree['rules'][number] }> = [
  { key: 'replied', label: 'Replied', rule: { field: 'replied', op: 'is_true' } },
  { key: 'leftOut', label: 'Left out', rule: { field: 'doNotContact', op: 'is_true' } },
  { key: 'whatsapp', label: 'Has WhatsApp', rule: { field: 'hasWhatsapp', op: 'is_true' } },
  { key: 'email', label: 'Has email', rule: { field: 'hasEmail', op: 'is_true' } },
];

/** The filter of the chips plus the drawer's rules. */
export function combined(filter: FilterTree | null, chips: string[]): FilterTree | null {
  const extra = QUICK.filter((q) => chips.includes(q.key)).map((q) => q.rule);
  if (!filter && extra.length === 0) return null;
  const base = filter ?? emptyFilter();
  if (extra.length === 0) return base;
  return { match: 'ALL', rules: extra, groups: [{ match: base.match, rules: base.rules }, ...base.groups].filter((g) => g.rules.length > 0).slice(0, 5) };
}

function useFields(org: string): FilterFieldDef[] {
  const f = useApi<Facets>(facetsPath(org));
  return useMemo(() => (f.data?.fields ?? []).map((x) => ({ key: x.key, label: x.label, kind: x.kind, options: x.options?.map((o) => ({ value: o.value, label: o.label })) })), [f.data]);
}

function FilterDrawer({ open, fields, value, onClose, onApply }: Readonly<{ open: boolean; fields: FilterFieldDef[]; value: FilterTree | null; onClose: () => void; onApply: (t: FilterTree | null) => void }>) {
  const { org } = usePortal();
  const [draft, setDraft] = useState<FilterTree>(value ?? emptyFilter());
  const [ask, setAsk] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => { if (open) setDraft(value ?? emptyFilter()); }, [open, value]);
  const live = useLiveCount(draft, fields, async (t, signal) => (await countAudience(org.slug, { filter: t }, signal)).count);
  const runAi = async () => {
    setBusy(true);
    try {
      const r = await aiFilter(org.slug, ask);
      setDraft(r.filter);
      notifySuccess(`The AI built a filter: ${r.count} match.`);
    } catch (e) {
      notifyError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Drawer anchor="right" open={open} onClose={onClose}>
      <Stack spacing={2} sx={{ p: 2, width: { xs: '100vw', sm: 560 } }} role="dialog" aria-label="Filter leads">
        <Typography variant="h6">Filter leads</Typography>
        <Stack direction="row" spacing={1}>
          <TextField size="small" fullWidth label="Ask AI" placeholder="Cafes in Pune that replied" value={ask} onChange={(e) => setAsk(e.target.value)} />
          <Button onClick={() => void runAi()} disabled={busy || !ask.trim()}>{busy ? 'Thinking…' : 'Build filter'}</Button>
        </Stack>
        <FilterBuilder fields={fields} value={draft} onChange={setDraft} count={live.count} counting={live.counting} countError={live.error} countLabel={(n) => `${n.toLocaleString()} leads match`} />
        <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
          <Button onClick={() => { onApply(null); onClose(); }}>Clear</Button>
          <Button variant="contained" onClick={() => { onApply(cleanFilter(draft, fields)); onClose(); }}>Apply</Button>
        </Stack>
      </Stack>
    </Drawer>
  );
}

/** The country a number dials ("+44 …" → United Kingdom); null without a + prefix. Shared codes join their names. */
export function countryOf(phone: string | null | undefined): string | null {
  const t = (phone ?? '').replace(/[\s()-]/g, '');
  if (!t.startsWith('+')) return null;
  const dials = [...new Set(COUNTRY_DIALS.map((c) => c.dial))].sort((a, b) => b.length - a.length);
  const dial = dials.find((d) => t.startsWith(d));
  if (!dial) return null;
  return COUNTRY_DIALS.filter((c) => c.dial === dial).map((c) => c.name).join(' / ');
}

/** Columns the server sorts by. */
export const SORTABLE = [{ key: 'name', label: 'Name' }, { key: 'stage', label: 'Stage' }, { key: 'city', label: 'City' }] as const;
export const CONTACT_PARAM = 'contact';

function ContactDrawer({ row, onClose }: Readonly<{ row: AudienceRow; onClose: () => void }>) {
  const { org } = usePortal();
  const leads = sectionPath(org.slug, 'leads');
  const [tab, setTab] = useState('overview');
  const saved = useApi<InsightAnswer>(insightPath(org.slug, row.id));
  const [busy, setBusy] = useState(false);
  const run = async () => {
    setBusy(true);
    try {
      await askInsight(org.slug, row.id);
      saved.reload();
    } catch (e) {
      notifyError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  const i = saved.data?.insight;
  const guard = useDiscardGuard(onClose);
  return (
    <Drawer anchor="right" open onClose={() => void guard.close()}>
      <Stack spacing={2} sx={{ p: 2, width: { xs: '100vw', sm: 460 } }} role="dialog" aria-label={row.name} {...guard.watch}>
        <Typography variant="h6">{row.name}</Typography>
        <Tabs value={tab} onChange={(_, v: string) => setTab(v)} aria-label="Contact">
          <Tab value="overview" label="Overview" />
          <Tab value="insight" label="Insight" />
          <Tab value="edit" label="Edit" />
        </Tabs>
        {tab === 'overview' && (
          <Stack spacing={0.5}>
            <Typography>Phone: {row.phone ?? '—'}</Typography>
            <Typography>WhatsApp: {row.whatsapp ?? '—'}</Typography>
            <Typography>Email: {row.email ?? '—'}</Typography>
            <Typography>Stage: {row.stageName}</Typography>
            <Typography>City: {[row.area, row.city].filter(Boolean).join(', ') || '—'}</Typography>
            <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }}>{[...row.tags, ...(saved.data?.aiTags ?? [])].map((t) => <Chip key={t} size="small" label={t} />)}</Stack>
            {row.leftOut && <StatusChip label="Left out of campaigns" tone="warn" />}
          </Stack>
        )}
        {tab === 'insight' && (
          <Stack spacing={1}>
            <Button variant="outlined" onClick={() => void run()} disabled={busy}>{busy ? 'Reading…' : i ? 'Ask again' : 'Ask AI'}</Button>
            {i ? (
              <Box aria-label="Insight">
                <Typography>{i.summary}</Typography>
                <Typography variant="body2">Intent: {i.intent}</Typography>
                <Typography variant="body2">Next step: {i.nextStep}</Typography>
                {i.reply && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>Suggested reply: {i.reply}</Typography>}
              </Box>
            ) : <Typography color="text.secondary">No insight yet.</Typography>}
          </Stack>
        )}
        {tab === 'edit' && (
          <Stack spacing={1}>
            <Button component={Link} to={`${leads}/${row.id}`} sx={{ alignSelf: 'flex-start' }}>Open the lead page</Button>
            <LeadEditor id={row.id} sectionPath={leads} onCancel={() => { guard.saved(); setTab('overview'); }} onSaved={() => { notifySuccess('Lead saved.'); onClose(); }} />
          </Stack>
        )}
      </Stack>
    </Drawer>
  );
}

function LeadsTab({ lists, reloadLists }: Readonly<{ lists: AudienceList[]; reloadLists: () => void }>) {
  const { org, session } = usePortal();
  const confirm = useConfirm();
  const manager = session.user.admin || org.role === 'owner' || org.role === 'admin';
  const fields = useFields(org.slug);
  const stats = useApi<AudienceStats>(statsPath(org.slug));
  const [q, setQ] = useState('');
  const [chips, setChips] = useState<string[]>([]);
  const [filter, setFilter] = useState<FilterTree | null>(null);
  const [list, setList] = useState('');
  const [drawer, setDrawer] = useState(false);
  const [page, setPage] = useState(0);
  const [size, setSize] = useState(25);
  const [data, setData] = useState<Page | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const [ticked, setTicked] = useState<string[]>([]);
  const [all, setAll] = useState(false);
  const [editing, setEditing] = useState(false);
  const [params, setParams] = useSearchParams();
  const openId = params.get(CONTACT_PARAM);
  const [fetched, setFetched] = useState<AudienceRow | null>(null);
  const setOpen = (r: AudienceRow | null) => setParams((p) => {
    const n = new URLSearchParams(p);
    if (r) n.set(CONTACT_PARAM, r.id); else n.delete(CONTACT_PARAM);
    return n;
  });
  const [sort, setSort] = useState<{ key: string; dir: 'asc' | 'desc' } | null>(null);
  const [tick, setTick] = useState(0);
  const [last, setLast] = useState<number | null>(null);
  const [sending, setSending] = useState<AudienceList | null>(null);
  const sel: Selector = { filter: combined(filter, chips), list: list || null, q };
  const target: Selector = all ? sel : { ids: ticked };
  const key = JSON.stringify(sel);
  const sorting = sort ? { sort: sort.key, dir: sort.dir } : {};

  useEffect(() => {
    const c = new AbortController();
    tablePage(org.slug, { ...JSON.parse(key) as Selector, page: page + 1, pageSize: size, ...(sort ? { sort: sort.key, dir: sort.dir } : {}) }, c.signal)
      .then((d) => { setData(d); setError(null); })
      .catch((e: unknown) => { if (!c.signal.aborted) setError(e as Error); });
    return () => c.abort();
  }, [org.slug, key, page, size, tick, sort]);

  // A contact opened from a link may not be on this page: read it by id.
  const onPage = openId ? (data?.items ?? []).find((r) => r.id === openId) ?? null : null;
  useEffect(() => {
    if (!openId || onPage || fetched?.id === openId) return undefined;
    const c = new AbortController();
    tablePage(org.slug, { ids: [openId], page: 1, pageSize: 10 }, c.signal)
      .then((d) => setFetched(d.items[0] ?? null))
      .catch(() => undefined);
    return () => c.abort();
  }, [org.slug, openId, onPage, fetched]);
  const open = onPage ?? (fetched?.id === openId ? fetched : null);
  const sortBy = (k: string) => { setSort((x) => (x?.key === k ? { key: k, dir: x.dir === 'asc' ? 'desc' : 'asc' } : { key: k, dir: 'asc' })); setPage(0); };
  const head = (k: string, label: string) => (
    <TableSortLabel active={sort?.key === k} direction={sort?.key === k ? sort.dir : 'asc'} onClick={() => sortBy(k)}>{label}</TableSortLabel>
  );

  const reload = () => { setTick((t) => t + 1); setTicked([]); setAll(false); stats.reload(); reloadLists(); };
  const picked = all ? data!.total : ticked.length;
  const act = async (fn: () => Promise<string>) => {
    try { notifySuccess(await fn()); reload(); } catch (e) { notifyError((e as Error).message); }
  };
  const rows = data?.items ?? [];
  const s = stats.data;

  return (
    <Stack spacing={2}>
      {s && (
        <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(140px, 1fr))', gap: 1.5 }}>
          <Stat label="Total" value={s.total} />
          <Stat label="Replied" value={s.replied} />
          <Stat label="Converted" value={s.converted} />
          <Stat label="Opted out" value={s.optedOut} />
          <Stat label="Reachable" value={s.sendable} hint="Have an address and were not left out." />
        </Box>
      )}
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={1} sx={{ alignItems: { md: 'center' } }}>
        <TextField size="small" label="Search" value={q} onChange={(e) => { setQ(e.target.value); setPage(0); }} />
        <TextField select size="small" label="List" value={list} onChange={(e) => { setList(e.target.value); setPage(0); }} sx={{ minWidth: 160 }}>
          <MenuItem value="">Every lead</MenuItem>
          {lists.map((l) => <MenuItem key={l.id} value={l.id}>{l.name}</MenuItem>)}
        </TextField>
        <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }} aria-label="Quick filters">
          {QUICK.map((c) => (
            <Chip key={c.key} label={c.label} color={chips.includes(c.key) ? 'primary' : 'default'} onClick={() => { setChips((x) => (x.includes(c.key) ? x.filter((k) => k !== c.key) : [...x, c.key])); setPage(0); }} />
          ))}
        </Stack>
        <Button onClick={() => setDrawer(true)}>{filter ? 'Edit filter' : 'Filter'}</Button>
        <Button component={Link} to={`${sectionPath(org.slug, 'leads')}/new`}>New lead</Button>
        <Button component={Link} to={sectionPath(org.slug, 'import')}>Import</Button>
        {manager && <Button color="warning" onClick={() => void (async () => {
          if (!(await confirm({ title: 'Clean data?', message: 'Removes leads and contacts without a valid phone number, and keeps one lead per number (the earliest). Removed leads go to the bin.', confirmLabel: 'Clean data' }))) return;
          await act(async () => { const r = await cleanData(org.slug); return `Removed ${r.removedInvalid} invalid and ${r.removedDuplicates} duplicate leads. ${r.remaining} remain.`; });
        })()}>Clean data</Button>}
      </Stack>
      {filter && <Alert severity="info" onClose={() => setFilter(null)}>Filter: {describeFilterTree(filter, fields)}</Alert>}
      {picked > 0 && (
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }} aria-label="Bulk actions">
          <Typography>{picked} selected</Typography>
          {!all && data && data.total > ticked.length && <Button size="small" onClick={() => setAll(true)}>Select all {data.total} matching</Button>}
          <Button size="small" onClick={() => setEditing(true)}>Edit</Button>
          <Button size="small" onClick={() => void (async () => {
            try {
              const made = await saveList(org.slug, null, { name: `Send ${new Date().toLocaleString()}`, description: `${picked} leads picked in Audience.`, kind: 'manual' });
              await bulkEdit(org.slug, target, { addLists: [made.id] });
              reloadLists();
              setSending(made);
            } catch (e) { notifyError((e as Error).message); }
          })()}>Send</Button>
          <Button size="small" onClick={() => void act(async () => { await startTagging(org.slug, target); return 'AI tagging started. Follow it in Jobs.'; })}>Tag with AI</Button>
          <Button size="small" onClick={() => void (async () => {
            try {
              const file = await exportAudience(org.slug, { ...target, ...sorting });
              downloadBlob(new Blob([file.csv], { type: 'text/csv' }), 'audience.csv');
              notifySuccess(`Exported ${file.total} leads.`);
            } catch (e) { notifyError((e as Error).message); }
          })()}>Export</Button>
          {manager && <Button size="small" color="error" onClick={() => void (async () => {
            if (!(await confirm({ title: `Delete ${picked} leads?`, message: 'They go to the bin and can be restored.', confirmLabel: 'Delete', destructive: true }))) return;
            await act(async () => `Deleted ${(await bulkDelete(org.slug, target)).deleted} leads.`);
          })()}>Delete</Button>}
          <Button size="small" onClick={() => { setTicked([]); setAll(false); }}>Clear</Button>
        </Stack>
      )}
      {error && !data && <Problem error={error} retry={() => setTick((t) => t + 1)} />}
      {!data && !error && <Loading />}
      {data && rows.length === 0 && <Empty>No leads match.</Empty>}
      {rows.length > 0 && (
        <>
          <ScrollBox label="Audience">
            <Table size="small" aria-label="Audience">
              <TableHead>
                <TableRow>
                  <TableCell padding="checkbox">
                    <Checkbox
                      slotProps={{ input: { 'aria-label': 'Select this page' } }}
                      checked={all || rows.every((r) => ticked.includes(r.id))}
                      onChange={(e) => { setAll(false); setTicked(e.target.checked ? rows.map((r) => r.id) : []); }}
                    />
                  </TableCell>
                  <TableCell>{head('name', 'Name')}</TableCell><TableCell>Phone</TableCell><TableCell>Country</TableCell><TableCell>{head('stage', 'Stage')}</TableCell><TableCell>{head('city', 'City')}</TableCell>
                  <TableCell>Area</TableCell><TableCell>Type</TableCell><TableCell>Tags</TableCell><TableCell>AI tags</TableCell><TableCell>Left out</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {rows.map((r, i) => (
                  <TableRow key={r.id} hover>
                    <TableCell padding="checkbox">
                      <Checkbox
                        slotProps={{ input: { 'aria-label': `Select ${r.name}` } }}
                        checked={all || ticked.includes(r.id)}
                        onChange={() => undefined}
                        onClick={(e) => {
                          const on = (e.target as HTMLInputElement).checked;
                          const span = e.shiftKey && last !== null ? rows.slice(Math.min(last, i), Math.max(last, i) + 1).map((x) => x.id) : [r.id];
                          setAll(false);
                          setLast(i);
                          setTicked((t) => (on ? [...new Set([...t, ...span])] : t.filter((x) => !span.includes(x))));
                        }}
                      />
                    </TableCell>
                    <TableCell><Button size="small" onClick={() => setOpen(r)}>{r.name}</Button></TableCell>
                    <TableCell>{r.whatsapp ?? r.phone ?? '—'}</TableCell>
                    <TableCell>{countryOf(r.whatsapp ?? r.phone) ?? '—'}</TableCell>
                    <TableCell>{r.stageName}</TableCell>
                    <TableCell>{r.city ?? '—'}</TableCell>
                    <TableCell>{r.area ?? '—'}</TableCell>
                    <TableCell>{r.leadType ?? '—'}</TableCell>
                    <TableCell>{r.tags.join(', ')}</TableCell>
                    <TableCell>{r.aiTags.length ? <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }}>{r.aiTags.map((t) => <Chip key={t} size="small" variant="outlined" label={t} />)}</Stack> : ''}</TableCell>
                    <TableCell>{r.leftOut ? 'Yes' : ''}{r.replied ? ' Replied' : ''}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
          <TablePagination component="div" count={data!.total} page={page} rowsPerPage={size} rowsPerPageOptions={[10, 25, 50, 100]} onPageChange={(_, p) => setPage(p)} onRowsPerPageChange={(e) => { setSize(Number(e.target.value)); setPage(0); }} />
        </>
      )}
      <FilterDrawer open={drawer} fields={fields} value={filter} onClose={() => setDrawer(false)} onApply={(t) => { setFilter(t); setPage(0); }} />
      {editing && <BulkEditDialog lists={lists} onClose={() => setEditing(false)} onSubmit={async (e) => {
        const r = await bulkEdit(org.slug, target, e);
        setEditing(false);
        notifySuccess(changedText(r));
        reload();
      }} />}
      {open && <ContactDrawer row={open} onClose={() => setOpen(null)} />}
      {sending && <NewSend lists={[...lists.filter((l) => l.id !== sending.id), sending]} initialList={sending.id} onClose={() => setSending(null)} onDone={() => { setSending(null); notifySuccess('Draft saved. Start it under Bulk sends.'); reload(); }} />}
    </Stack>
  );
}

function ListDialog({ fields, initial, onClose, onSaved }: Readonly<{ fields: FilterFieldDef[]; initial: Partial<AudienceList>; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(listSchema, {
    defaultValues: { name: initial.name ?? '', description: initial.description ?? '', kind: initial.kind ?? 'filter', filter: initial.filter ?? emptyFilter() },
    onSubmit: async ({ filter, ...list }) => {
      await saveList(org.slug, initial.id ?? null, { ...list, filter: list.kind === 'manual' ? null : cleanFilter(filter, fields) });
      onSaved();
    },
  });
  const kind = form.watch('kind');
  return (
    <FormDialog title={initial.id ? 'Edit list' : 'New list'} submitLabel="Save list" maxWidth="md" form={form} onClose={onClose}>
      <FormText name="name" label="Name" />
      <FormText name="description" label="Description" />
      <FormSelect
        name="kind" label="Kind"
        options={[{ value: 'filter', label: 'Saved filter' }, { value: 'manual', label: 'By hand (add leads from the Leads tab)' }, ...(kind === 'ai' ? [{ value: 'ai', label: 'Suggested by AI' }] : [])]}
      />
      {kind !== 'manual' && (
        <FormField<FilterTree> name="filter">
          {({ value, onChange, error }) => (
            <>
              <FilterBuilder fields={fields} value={value} onChange={onChange} />
              {error && <Typography color="error">{error}</Typography>}
            </>
          )}
        </FormField>
      )}
    </FormDialog>
  );
}

function ListsTab({ lists, loading, error, reload }: Readonly<{ lists: AudienceList[]; loading: boolean; error: Error | null; reload: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const fields = useFields(org.slug);
  const [editing, setEditing] = useState<Partial<AudienceList> | null>(null);
  const [suggestions, setSuggestions] = useState<Suggestion[] | null>(null);
  const [busy, setBusy] = useState(false);
  const suggest = async () => {
    setBusy(true);
    try { setSuggestions((await aiLists(org.slug)).items); } catch (e) { notifyError((e as Error).message); } finally { setBusy(false); }
  };
  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={1}>
        <Button variant="contained" onClick={() => setEditing({})}>New list</Button>
        <Button onClick={() => void suggest()} disabled={busy}>{busy ? 'Thinking…' : 'Suggest lists with AI'}</Button>
      </Stack>
      {suggestions && (
        <Stack spacing={1} aria-label="Suggested lists">
          {suggestions.length === 0 && <Typography color="text.secondary">The AI had no useful suggestion.</Typography>}
          {suggestions.map((s) => (
            <Stack key={s.name} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Typography sx={{ flex: 1 }}>{s.name} — {s.count} leads. {s.description}</Typography>
              <Button size="small" onClick={() => setEditing({ name: s.name, description: s.description, kind: 'ai', filter: s.filter })}>Keep</Button>
            </Stack>
          ))}
        </Stack>
      )}
      {error && <Problem error={error} retry={reload} />}
      {loading && lists.length === 0 && <Loading />}
      {!loading && lists.length === 0 && <Empty>No lists yet.</Empty>}
      {lists.length > 0 && (
        <ScrollBox label="Lists">
          <Table size="small" aria-label="Lists">
            <TableHead><TableRow><TableCell>List</TableCell><TableCell>Kind</TableCell><TableCell align="right">Leads</TableCell><TableCell align="right">Reachable</TableCell><TableCell align="right">Actions</TableCell></TableRow></TableHead>
            <TableBody>
              {lists.map((l) => (
                <TableRow key={l.id}>
                  <TableCell>{l.name}{l.description && <Typography variant="caption" sx={{ display: "block" }} color="text.secondary">{l.description}</Typography>}</TableCell>
                  <TableCell>{l.kind === 'manual' ? 'By hand' : l.kind === 'ai' ? 'AI' : 'Saved filter'}</TableCell>
                  <TableCell align="right">{l.count}</TableCell>
                  <TableCell align="right">{l.sendable}</TableCell>
                  <TableCell align="right">
                    <Button size="small" onClick={() => setEditing(l)}>Edit</Button>
                    <Button size="small" color="error" onClick={() => void (async () => {
                      if (!(await confirm({ title: `Delete “${l.name}”?`, message: 'The leads stay; only the list goes.', confirmLabel: 'Delete', destructive: true }))) return;
                      try { await deleteList(org.slug, l.id); notifySuccess('List deleted.'); reload(); } catch (e) { notifyError((e as Error).message); }
                    })()}>Delete</Button>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
      {editing && <ListDialog fields={fields} initial={editing} onClose={() => setEditing(null)} onSaved={() => { setEditing(null); setSuggestions(null); notifySuccess('List saved.'); reload(); }} />}
    </Stack>
  );
}

export function AudiencePage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const lists = useApi<{ items: AudienceList[] }>(listsPath(org.slug));
  const items = lists.data?.items ?? [];
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Everyone you can reach: filter them, keep lists and send to many at once." />
      <UrlTabs
        label="Audience"
        items={[
          { value: 'leads', label: 'Leads', content: <LeadsTab lists={items} reloadLists={lists.reload} /> },
          { value: 'lists', label: 'Lists', count: lists.data ? items.length : null, content: <ListsTab lists={items} loading={lists.loading} error={lists.error} reload={lists.reload} /> },
          { value: 'sends', label: 'Bulk sends', content: <BulkSends lists={items} /> },
          { value: 'safety', label: 'Safety', content: <SafetyPanel /> },
        ]}
      />
    </Stack>
  );
}
