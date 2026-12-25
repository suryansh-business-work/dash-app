/** Manual test cases: a table, a board whose cards are dragged from column to column, and one case with `?case=`. */
import {
  listQuery, Loading, moduleApi, ModuleDataTable, orgApi, Problem, recordApi, request, SectionHeader, StatusChip, UrlTabs, useApi, useChoices, useConfirm, useDebounced, usePortal,
  withQuery, type Board as BoardAnswer, type PortalRecord,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { textOf, type SavedSettings } from './api.ts';
import { CaseDetail } from './CaseDetail.tsx';
import { CaseDialog } from './CaseDialog.tsx';
import { Due, ProjectFilter, SelectField, Severity, useAct, useUrl } from './common.tsx';

function Table() {
  const { definition } = usePortal();
  const url = useUrl();
  const project = url.get('project');
  return (
    <ModuleDataTable
      module={definition.modules.find((m) => m.id === 'cases')!} tableId="tests.cases" onRowClick={(c) => url.set({ case: c.id })} emptyText="No test cases here yet."
      externalFilters={project ? [{ field: 'project', op: 'eq', value: project }] : []}
    />
  );
}

/** The board: a column per stage (the organization's own list), which may have a limit. A card is dragged, or moved with its select. */
function Board() {
  const { org } = usePortal();
  const url = useUrl();
  const priorities = useChoices('cases', 'priority');
  const areas = useChoices('cases', 'area');
  const environments = useChoices('cases', 'environment');
  const [q, setQ] = useState('');
  const [priority, setPriority] = useState('');
  const [area, setArea] = useState('');
  const [environment, setEnvironment] = useState('');
  const [dragged, setDragged] = useState<PortalRecord | null>(null);
  const search = useDebounced(q, 300);
  const { busy, act } = useAct();
  const confirm = useConfirm();
  const limits = useApi<SavedSettings>(`${orgApi(org.slug)}/tests-settings`).data?.settings.columnLimits ?? {};
  const { data, error, reload } = useApi<BoardAnswer>(
    withQuery(`${moduleApi(org.slug, 'cases')}/board`, listQuery({ q: search, filters: { project: url.get('project'), priority, area, environment, retired: 'false' } })),
  );
  const move = async (card: PortalRecord, stage: string) => {
    setDragged(null);
    if (textOf(card, 'stage') === stage) return;
    const to = data?.columns.find((c) => c.value === stage);
    const limit = limits[stage];
    if (to && limit && to.total >= limit) {
      const go = await confirm({
        title: `${to.label} is full`, message: `It has ${to.total} cards and should hold ${limit}. Finish one of them first, or move this one anyway.`, confirmLabel: 'Move anyway',
      });
      if (!go) return;
    }
    await act(() => request(recordApi(org.slug, 'cases', card.id), { method: 'PUT', body: { version: card.version, values: { ...card.values, stage } } }), 'Moved.');
    reload();
  };
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  const stages = data.columns.filter((c) => c.value !== '');
  return (
    <Stack spacing={1.5}>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <TextField size="small" label="Search" value={q} onChange={(e) => setQ(e.target.value)} sx={{ width: 240 }} />
        <SelectField label="Priority" width={160} all="All priorities" options={priorities.options} value={priority} onChange={setPriority} />
        <SelectField label="App or area" width={180} all="All apps and areas" options={areas.options} value={area} onChange={setArea} />
        <SelectField label="Environment" width={180} all="All environments" options={environments.options} value={environment} onChange={setEnvironment} />
      </Stack>
      <Box sx={{ display: 'grid', gridAutoFlow: 'column', gridAutoColumns: 'minmax(230px, 1fr)', gap: 1, overflowX: 'auto', pb: 1 }}>
        {data.columns.map((column) => (
          <Box
            key={column.value} component="section" aria-label={`${column.label}: ${column.total}`}
            onDragOver={(e) => { if (dragged && column.value) e.preventDefault(); }}
            onDrop={(e) => { e.preventDefault(); if (dragged) void move(dragged, column.value); }}
            sx={{ bgcolor: 'action.hover', border: 1, borderColor: 'divider', borderRadius: 1, p: 1, minHeight: 200 }}
          >
            <Stack direction="row" sx={{ justifyContent: 'space-between', mb: 1 }}>
              <Typography variant="subtitle2">{column.label}</Typography>
              <Count total={column.total} limit={limits[column.value]} />
            </Stack>
            <Stack spacing={1}>
              {column.items.map((card) => (
                <Paper
                  key={card.id} variant="outlined" draggable={!busy} aria-label={textOf(card, 'title')} component="article"
                  onDragStart={() => setDragged(card)} onDragEnd={() => setDragged(null)}
                  sx={{ p: 1, cursor: 'grab', opacity: dragged?.id === card.id ? 0.5 : 1 }}
                >
                  <Link component="button" onClick={() => url.set({ case: card.id })} sx={{ textAlign: 'left', fontWeight: 600, overflowWrap: 'anywhere' }}>{textOf(card, 'title')}</Link>
                  <Stack direction="row" sx={{ gap: 0.5, my: 0.75, flexWrap: 'wrap' }}>
                    <Severity value={textOf(card, 'priority')} label={priorities.label(textOf(card, 'priority'))} />
                    {textOf(card, 'assignee') && <StatusChip label={textOf(card, 'assignee')} />}
                  </Stack>
                  {textOf(card, 'dueDate') && <Typography variant="caption" component="div" sx={{ mb: 0.75 }}>Due <Due day={textOf(card, 'dueDate')} waits /></Typography>}
                  <SelectField label="Move to" disabled={busy} options={stages} value={textOf(card, 'stage')} onChange={(stage) => void move(card, stage)} />
                </Paper>
              ))}
              {column.total > column.items.length && <Typography variant="caption">{column.total - column.items.length} more: use the table to see all.</Typography>}
            </Stack>
          </Box>
        ))}
      </Box>
    </Stack>
  );
}

/** How many cards a column has, of how many it should hold. */
function Count({ total, limit }: Readonly<{ total: number; limit: number | undefined }>) {
  if (!limit) return <StatusChip label={String(total)} />;
  return <StatusChip label={`${total} of ${limit}`} tone={total > limit ? 'bad' : total === limit ? 'warn' : 'neutral'} />;
}

export function Cases({ title }: Readonly<{ title: string }>) {
  const url = useUrl();
  const [adding, setAdding] = useState(false);
  const open = url.get('case');
  if (open) return <CaseDetail key={open} id={open} />;
  return (
    <Stack spacing={1.5}>
      <SectionHeader
        title={title} description="Checks people do by hand: what to do, and what should happen."
        actions={<><ProjectFilter /><Button variant="contained" onClick={() => setAdding(true)}>New test case</Button></>}
      />
      <UrlTabs label="Test cases" items={[{ value: 'table', label: 'Table', content: <Table /> }, { value: 'board', label: 'Board', content: <Board /> }]} />
      {adding && (
        <CaseDialog
          start={url.get('project') ? { project: url.get('project') } : {}} onClose={() => setAdding(false)}
          onSaved={(saved) => { setAdding(false); url.set({ case: saved.id }); }}
        />
      )}
    </Stack>
  );
}
