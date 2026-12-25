/**
 * The leads table: the page tools (Manage
 * services, Fill with AI, Template, Import, Export), server-side search, filters, sort and pages, saved views, the
 * quality ring with its quick view, duplicate chips, email status badges, red rows under 50 points, Nearby (a
 * position, or a city and area of the location list), Locate leads and Recalculate scores (background jobs) and
 * delete with a confirm.
 */
import {
  DataTable, sectionPath, useStaffSearch, EmailStatusBadge, EmailStatusProvider, formatDate, JobsDrawer, notifyError, notifySuccess, ScoreQuickView, SectionHeader, StatusChip,
  useApi, useConfirm, usePortal, type BulkAction, type TableSelection, type DataColumn, type FetchRows,
} from '@dashapp/platform-ui';
import AutoFixHigh from '@mui/icons-material/AutoFixHigh';
import Description from '@mui/icons-material/Description';
import FileDownload from '@mui/icons-material/FileDownload';
import FileUpload from '@mui/icons-material/FileUpload';
import Handyman from '@mui/icons-material/Handyman';
import Alert from '@mui/material/Alert';
import Dialog from '@mui/material/Dialog';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { useCallback, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { allStagesPath, type Stage } from '../api.ts';
import { labelOf, QualificationChip, StageChip, useLeadTypes } from '../common.tsx';
import { deleteLead, leadsPath, listLeads, metaPath, startLocate, startRescore, tableQuery, type FormMeta, type LeadRow } from './api.ts';
import { FileImport, FillWithAi, useImportFields } from './import/ImportPage.tsx';
import { distanceText } from './model.ts';
import { useEmailStatusStore } from './useEmailStatusStore.ts';
import { deviceName, knownLabel } from './detail/KnownPeople.tsx';
import { bulkDelete, bulkEdit, listsPath, type AudienceList } from './audience/api.ts';
import { BulkEditDialog, changedText } from './audience/BulkEditDialog.tsx';
import { NearbyChip, NearbyDialog, resultText, type NearSearch } from './Nearby.tsx';

const str = (v: unknown) => (typeof v === 'string' ? v : '');
export const LOW_QUALITY = 50;
/** What the filter on "Member or customer" offers. */
/** The bulk actions here take only ticked rows (`scopes`). */
const idsOf = (s: TableSelection<LeadRow>) => (s as Extract<TableSelection<LeadRow>, { kind: 'rows' }>).ids;
const APP_OPTIONS = [
  { value: 'app', label: 'Signed in to an app' },
  { value: 'none', label: 'No app' },
];
const KNOWN_OPTIONS = [
  { value: 'member', label: 'Member' }, { value: 'customer', label: 'Customer' }, { value: 'team', label: 'Team member' }, { value: 'none', label: 'Not known' },
];

/** High red, Medium amber, Low grey. */
export function PriorityChip({ value, label }: Readonly<{ value: string; label: string }>) {
  if (!value) return null;
  return <StatusChip label={label} tone={value === 'high' ? 'bad' : value === 'medium' ? 'warn' : 'neutral'} />;
}

/** The first contact's mobile (the row's second line). */
export function firstMobile(row: LeadRow): string {
  try {
    const rows = JSON.parse(str(row.values.contacts) || '[]') as Array<{ phone?: string }>;
    return rows.find((c) => c.phone)?.phone ?? str(row.values.phone);
  } catch {
    return str(row.values.phone);
  }
}

/** The page tools beside the title. */
export function LeadsToolbar({ onManageServices, onFillWithAi, onDownloadTemplate, onImport, onExport }: Readonly<{
  onManageServices: () => void; onFillWithAi: () => void; onDownloadTemplate: () => void; onImport: () => void; onExport: () => void;
}>) {
  return (
    <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
      <Tooltip describeChild title="Manage the catalogue of services offered"><Button variant="outlined" startIcon={<Handyman />} onClick={onManageServices}>Manage Services</Button></Tooltip>
      <Tooltip describeChild title="Paste a free-text description and let AI populate the form"><Button variant="outlined" color="secondary" startIcon={<AutoFixHigh />} onClick={onFillWithAi}>Fill with AI</Button></Tooltip>
      <Tooltip describeChild title="Download a blank Excel template with instructions"><Button variant="outlined" startIcon={<Description />} onClick={onDownloadTemplate}>Template</Button></Tooltip>
      <Button variant="outlined" startIcon={<FileUpload />} onClick={onImport}>Import</Button>
      <Tooltip describeChild title="Download every lead as an Excel file"><Button variant="outlined" startIcon={<FileDownload />} onClick={onExport}>Export all</Button></Tooltip>
    </Stack>
  );
}

/** Import or Fill with AI in a dialog over the list; the list reloads when it closes. */
function ToolDialog({ tool, onClose }: Readonly<{ tool: 'import' | 'ai'; onClose: () => void }>) {
  const fields = useImportFields();
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="lead-tool-title">
      <DialogTitle id="lead-tool-title">{tool === 'import' ? 'Import leads' : 'Fill with AI'}</DialogTitle>
      <DialogContent>
        {fields.error && <Alert severity="error">{fields.error.message}</Alert>}
        {fields.data && (tool === 'import' ? <FileImport fields={fields.data.fields} /> : <FillWithAi fields={fields.data.fields} />)}
        <Stack direction="row" sx={{ justifyContent: 'flex-end', mt: 2 }}><Button onClick={onClose}>Close</Button></Stack>
      </DialogContent>
    </Dialog>
  );
}

/** Tags, a list and the campaign flag for the leads ticked in the table. */
function EditTicked({ ids, onClose, onSaved }: Readonly<{ ids: string[]; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const lists = useApi<{ items: AudienceList[] }>(listsPath(org.slug));
  return (
    <BulkEditDialog
      lists={lists.data?.items ?? []} onClose={onClose}
      onSubmit={async (edit) => {
        notifySuccess(changedText(await bulkEdit(org.slug, { ids }, edit)));
        onSaved();
      }}
    />
  );
}

/** Starts a download of `href` (the template or the export). */
function download(href: string) {
  const a = document.createElement('a');
  a.href = href;
  a.rel = 'noopener';
  document.body.appendChild(a);
  a.click();
  a.remove();
}

export function LeadList({ title, onOpen, onEdit, onNew }: Readonly<{ title: string; onOpen: (id: string) => void; onEdit: (id: string) => void; onNew: () => void }>) {
  const { org, definition, session } = usePortal();
  const manager = session.user.admin || org.role === 'owner' || org.role === 'admin';
  const [ticked, setTicked] = useState<string[] | null>(null);
  const navigate = useNavigate();
  const meta = useApi<FormMeta>(metaPath(org.slug));
  const staff = useStaffSearch('', { limit: 50 });
  const [tool, setTool] = useState<'import' | 'ai' | null>(null);
  const confirm = useConfirm();
  const stages = useApi<{ stages: Stage[] }>(allStagesPath(org.slug));
  const types = useLeadTypes();
  const [near, setNear] = useState<NearSearch | null>(null);
  const [nearOpen, setNearOpen] = useState(false);
  const [found, setFound] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const refetch = useRef<(() => void) | null>(null);
  const store = useEmailStatusStore(org.slug);

  const leads = definition.modules.find((m) => m.id === 'leads');
  const optionsOf = (key: string) => (leads?.fields.find((f) => f.key === key)?.options ?? []).map((o) => ({ value: o.value, label: o.label }));
  const stageList = stages.data?.stages ?? [];
  const staffOptions = staff.items.map((m) => ({ value: m.email, label: m.name || m.email }));
  const categoryOptions = [...new Set(meta.data?.categories ?? [])].map((c) => ({ value: c, label: c }));
  const locate = async () => {
    try {
      await startLocate(org.slug);
      notifySuccess('Locating leads on the map. Follow it in Background jobs.');
    } catch (e) {
      notifyError(e instanceof Error ? e.message : 'The job could not start');
    }
  };

  const fetchRows = useCallback<FetchRows<LeadRow>>(async (query, signal) => {
    const page = await listLeads(org.slug, tableQuery({ ...query, sort: near && (!query.sort || query.sort.field === 'nextFollowUp') ? { field: 'distanceKm', dir: 'asc' } : query.sort }, near), signal);
    if (near) setFound(resultText(page.total, page.unlocated, near.radiusKm));
    return { rows: page.items, total: page.total };
  }, [org.slug, near]);

  const remove = async (row: LeadRow) => {
    const ok = await confirm({ title: 'Delete this lead?', message: `“${str(row.values.name)}” and its quality data will be deleted.`, confirmLabel: 'Delete', destructive: true });
    if (!ok) return;
    try {
      await deleteLead(org.slug, row.id, row.version);
      notifySuccess('Lead deleted');
      refetch.current?.();
    } catch (e) {
      notifyError(e instanceof Error ? e.message : 'Deleting failed');
    }
  };

  const rescore = async () => {
    const ok = await confirm({ title: 'Recalculate every score?', message: 'Every lead is scored again with the published quality model. It runs in the background.', confirmLabel: 'Recalculate' });
    if (!ok) return;
    try {
      await startRescore(org.slug);
      notifySuccess('Recalculating scores. Follow it in Background jobs.');
    } catch (e) {
      notifyError(e instanceof Error ? e.message : 'The job could not start');
    }
  };

  const bulkActions: BulkAction<LeadRow>[] = [
    { id: 'edit', label: 'Tags and lists', scopes: ['rows'], keepSelection: true, run: (s) => setTicked(idsOf(s)) },
    ...(manager ? [{
      id: 'delete', label: 'Delete', scopes: ['rows'] as const, destructive: true, confirm: (n: number) => `Delete ${n} leads? They go to the bin and can be restored.`,
      run: async (s: TableSelection<LeadRow>) => notifySuccess(`Deleted ${(await bulkDelete(org.slug, { ids: idsOf(s) })).deleted} leads.`),
    }] : []),
  ];

  const columns: DataColumn<LeadRow>[] = [
    {
      field: 'name', header: 'Name', hideable: false, minWidth: 200, value: (r) => str(r.values.name),
      render: (r) => (
        <Stack spacing={0.25}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
            <Typography variant="body2" sx={{ fontWeight: 600 }}>{str(r.values.name)}</Typography>
            {r.isDuplicate && <Chip size="small" color="warning" label="Duplicate" />}
          </Stack>
          {firstMobile(r) && <Typography variant="caption" color="text.secondary">{firstMobile(r)}</Typography>}
        </Stack>
      ),
    },
    { field: 'leadType', header: 'Type', type: 'enum', options: types, value: (r) => str(r.values.leadType), render: (r) => labelOf(types, str(r.values.leadType)) },
    { field: 'platform', header: 'Platform', type: 'enum', options: optionsOf('platform'), hidden: true, value: (r) => str(r.values.platform) },
    { field: 'email', header: 'Email', value: (r) => str(r.values.email), render: (r) => (str(r.values.email) ? <Stack direction="row" spacing={0.5} sx={{ alignItems: 'center' }}><span>{str(r.values.email)}</span><EmailStatusBadge email={str(r.values.email)} /></Stack> : '') },
    { field: 'city', header: 'City', value: (r) => str(r.values.city) },
    {
      field: 'pipelineStage', header: 'Status', type: 'enum', options: stageList.map((s) => ({ value: s.key, label: s.name })), value: (r) => str(r.values.pipelineStage),
      render: (r) => {
        const s = stageList.find((x) => x.key === r.values.pipelineStage);
        return s ? <StageChip name={s.name} tone={s.tone} /> : str(r.values.pipelineStage);
      },
    },
    {
      field: 'known', header: 'Member or customer', type: 'enum', options: KNOWN_OPTIONS, value: (r) => r.knownPerson?.kind ?? 'none',
      render: (r) => (r.knownPerson ? <StatusChip label={knownLabel(r.knownPerson)} tone="good" /> : ''),
    },
    {
      field: 'devices', header: 'Uses an app', type: 'enum', options: APP_OPTIONS, value: (r) => (r.knownPerson?.devices.length ? 'app' : 'none'),
      render: (r) => r.knownPerson?.devices.map(deviceName).join('; ') ?? '',
    },
    { field: 'lastSeen', header: 'Last seen', type: 'date', value: (r) => r.knownPerson?.lastSeen || null, render: (r) => (r.knownPerson?.lastSeen ? formatDate(r.knownPerson.lastSeen) : '') },
    { field: 'priority', header: 'Priority', type: 'enum', options: optionsOf('priority'), value: (r) => str(r.values.priority), render: (r) => <PriorityChip value={str(r.values.priority)} label={labelOf(optionsOf('priority'), str(r.values.priority))} /> },
    { field: 'category', header: 'Category', type: 'enum', options: categoryOptions, hidden: true, value: (r) => str(r.values.category) },
    { field: 'assignee', header: 'Assigned to', type: 'enum', options: staffOptions, render: (r) => r.assigneeName || str(r.values.owner), exportValue: (r) => r.assigneeName || str(r.values.owner) || null },
    { field: 'nextFollowUp', header: 'Next follow-up', type: 'date', value: (r) => str(r.values.nextFollowUp) || null, render: (r) => (str(r.values.nextFollowUp) ? formatDate(str(r.values.nextFollowUp)) : '') },
    { field: 'createdAt', header: 'Created', type: 'date', value: (r) => r.createdAt, render: (r) => formatDate(r.createdAt) },
    {
      field: 'score', header: 'Quality score', type: 'number', value: (r) => r.quality?.score ?? null,
      render: (r) => (r.quality ? (
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }} data-stop-row-click>
          <ScoreQuickView
            score={r.quality.score}
            max={r.quality.maxScore || 100}
            classification={r.quality.classificationLabel || null}
            factors={r.quality.factors}
            label={`Quality of ${str(r.values.name)}`}
            footer={<Button size="small" onClick={() => onOpen(`${r.id}?tab=quality`)}>Open quality tab</Button>}
          />
          <QualificationChip value={r.quality.qualification} />
        </Stack>
      ) : <Typography variant="caption" color="text.secondary">Not scored</Typography>),
    },
    { field: 'qualification', header: 'Qualification', type: 'enum', hidden: true, options: [{ value: 'qualified', label: 'Qualified' }, { value: 'not-qualified', label: 'Not qualified' }, { value: 'pending-verification', label: 'Pending verification' }], value: (r) => r.quality?.qualification ?? '' },
    { field: 'verification', header: 'Verification', type: 'enum', hidden: true, options: [{ value: 'verified', label: 'Verified' }, { value: 'in-progress', label: 'In progress' }, { value: 'unverified', label: 'Unverified' }], value: (r) => r.quality?.verification ?? '' },
    { field: 'classification', header: 'Classification', hidden: true, value: (r) => r.quality?.classificationLabel || null },
    { field: 'failedGates', header: 'Failed gates', type: 'boolean', hidden: true, value: (r) => (r.quality ? r.quality.failedGates.length > 0 : null), render: (r) => (r.quality?.failedGates.length ? r.quality.failedGates.join(', ') : '') },
    { field: 'followers', header: 'Followers', type: 'number', hidden: true, value: (r) => r.followers ?? null },
    { field: 'members', header: 'Members', type: 'number', hidden: true, value: (r) => r.members ?? null },
    ...(near ? [{
      field: 'distanceKm', header: 'Distance', type: 'number' as const, value: (r: LeadRow) => r.distanceKm,
      render: (r: LeadRow) => (r.distanceKm === null ? '' : <Tooltip describeChild title={`Located by ${r.geoPrecision ?? 'pin'}`}><span>{distanceText(r.distanceKm)} · {(r.geoPrecision ?? 'pin').toUpperCase()}</span></Tooltip>),
    }] : []),
    {
      field: 'actions', header: 'Actions', type: 'actions', render: (r) => (
        <Stack direction="row" data-stop-row-click>
          <Button size="small" onClick={() => onOpen(r.id)}>View</Button>
          <Button size="small" onClick={() => onEdit(r.id)}>Edit</Button>
          <IconButton size="small" color="error" aria-label={`Delete ${str(r.values.name)}`} onClick={() => void remove(r)}>✕</IconButton>
        </Stack>
      ),
    },
  ];

  return (
    <EmailStatusProvider store={store}>
      <Stack spacing={2}>
        <SectionHeader
          title={title}
          description="Every lead, whatever its type. Search, filter and save views; open a lead for its quality, history and follow-ups."
          actions={(
            <Stack direction="row" spacing={1}>
              <JobsDrawer kind="lead-rescore" title="Score recalculations" />
              <JobsDrawer kind="lead-locate" title="Locating leads" />
              <Button variant="contained" color="inherit" onClick={onNew}>New lead</Button>
            </Stack>
          )}
        />
        <LeadsToolbar
          onManageServices={() => navigate(sectionPath(org.slug, 'services-offered'))}
          onFillWithAi={() => setTool('ai')}
          onDownloadTemplate={() => download(`${leadsPath(org.slug)}/import-template`)}
          onImport={() => setTool('import')}
          onExport={() => download(`/api/o/${encodeURIComponent(org.slug)}/m/leads/export?format=xlsx`)}
        />
        {tool && <ToolDialog tool={tool} onClose={() => { setTool(null); refetch.current?.(); }} />}
        {error && <Alert severity="error" onClose={() => setError(null)}>{error}</Alert>}
        {near && (
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
            <NearbyChip near={near} onClear={() => { setNear(null); setFound(null); }} />
            {found && <Typography variant="body2" role="status">{found}</Typography>}
          </Stack>
        )}
        <DataTable<LeadRow>
          tableId="crm-leads"
          ariaLabel="Leads"
          columns={columns}
          fetchRows={fetchRows}
          getRowId={(r) => r.id}
          rowLabel={(r) => str(r.values.name)}
          onRowClick={(r) => onOpen(r.id)}
          bulkActions={bulkActions}
          rowTone={(r) => (r.quality && r.quality.score < LOW_QUALITY ? 'bad' : undefined)}
          defaultSort={{ field: 'nextFollowUp', dir: 'asc' }}
          searchPlaceholder="Search name, city, phone or email"
          refetchRef={refetch}
          emptyText={(
            <Stack spacing={1} sx={{ alignItems: 'center', py: 2 }}>
              <Typography>No leads yet.</Typography>
              <Button variant="outlined" onClick={onNew}>New lead</Button>
            </Stack>
          )}
          toolbarActions={(
            <Stack direction="row" spacing={1}>
              <Button color="inherit" onClick={() => setNearOpen(true)}>Nearby</Button>
              <Button color="inherit" onClick={() => void locate()}>Locate leads</Button>
              <Button color="inherit" onClick={() => void rescore().catch((e: unknown) => setError(String(e)))}>Recalculate scores</Button>
            </Stack>
          )}
        />
        {ticked && <EditTicked ids={ticked} onClose={() => setTicked(null)} onSaved={() => { setTicked(null); refetch.current?.(); }} />}
        <NearbyDialog open={nearOpen} initial={near} onClose={() => setNearOpen(false)} onSearch={(n) => setNear(n)} />
      </Stack>
    </EmailStatusProvider>
  );
}
