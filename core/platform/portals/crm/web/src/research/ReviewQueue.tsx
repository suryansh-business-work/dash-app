/**
 * The review queue: candidates paged on the server with search, filters and sort, bulk Add and Reject, the
 * approval outcomes, the drawer, and "Add candidate" (checked for duplicates first).
 */
import {
  type BulkAction, type ColumnFilter, type DataColumn, DataTable, type FetchRows, FormDialog, FormSelect, FormText, notifySuccess, ScoreRing, sectionPath, StatusChip, usePortal,
  useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { bandTone, QualificationChip, useLeadTypes, useOfferedLeadTypes } from '../common.tsx';
import {
  approveCandidates, checkDuplicates, listCandidates, MAX_PICK, ORIGIN, queryString, rejectCandidates, saveCandidates, STATUS,
  type Approval, type CandidateRow, type SaveReport,
} from './api.ts';
import { candidateSchema } from '../schemas.ts';
import { ErrorBoundary } from '../shared/ErrorBoundary.tsx';
import { CandidateDrawer } from './CandidateDrawer.tsx';
import { ApprovalOutcomes, ApproveDialog, RejectDialog } from './DecisionDialogs.tsx';

const QUALIFICATION = [
  { value: 'qualified', label: 'Qualified' },
  { value: 'not-qualified', label: 'Not qualified' },
  { value: 'pending-verification', label: 'Pending verification' },
];

/** The first phone and email, then "+N more". */
export function contactsCell(r: Pick<CandidateRow, 'phones' | 'emails'>): string {
  const all = [...r.phones, ...r.emails];
  const shown = [r.phones[0], r.emails[0]].filter(Boolean) as string[];
  const more = all.length - shown.length;
  return shown.length ? `${shown.join(' · ')}${more > 0 ? ` +${more} more` : ''}` : '—';
}

export function ReviewQueue({ jobLabel }: Readonly<{ jobLabel: (id: string) => string }>) {
  const org = usePortal().org.slug;
  const types = useLeadTypes();
  const [params, setParams] = useSearchParams();
  const job = params.get('job') ?? '';
  const refetch = useRef<(() => void) | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [approving, setApproving] = useState<string[] | null>(null);
  const [rejecting, setRejecting] = useState<string[] | null>(null);
  const [outcomes, setOutcomes] = useState<Approval | null>(null);
  const [adding, setAdding] = useState(false);
  const [reload, setReload] = useState(0);
  const leadHref = useCallback((id: string) => `${sectionPath(org, 'leads')}/${encodeURIComponent(id)}`, [org]);

  const fetchRows = useCallback<FetchRows<CandidateRow>>(
    (q, signal) => listCandidates(org, queryString(q), signal),
    [org],
  );
  const externalFilters = useMemo<ColumnFilter[]>(() => (job ? [{ field: 'job', op: 'eq', value: job }] : []), [job]);
  const after = () => {
    refetch.current?.();
    setReload((n) => n + 1);
  };

  const columns = useMemo<DataColumn<CandidateRow>[]>(() => [
    {
      field: 'name', header: 'Name', sortable: true, filterable: false, hideable: false, minWidth: 180,
      render: (r) => (
        <Stack>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{r.name}</Typography>
          {r.socialProfile && <Link variant="caption" href={r.socialProfile} target="_blank" rel="noreferrer">Social profile</Link>}
        </Stack>
      ),
    },
    { field: 'leadType', header: 'Lead type', type: 'enum', options: types, sortable: true, filterable: true },
    {
      field: 'score', header: 'Score', type: 'number', sortable: true, filterable: true,
      render: (r) => (
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <ScoreRing score={r.score} size={32} />
          {r.classification && <StatusChip label={r.classification} tone={bandTone(r.tone)} />}
        </Stack>
      ),
    },
    { field: 'qualification', header: 'Qualification', type: 'enum', options: QUALIFICATION, sortable: true, filterable: true, render: (r) => <QualificationChip value={r.qualification} /> },
    { field: 'city', header: 'City and area', sortable: true, filterable: true, render: (r) => [r.area, r.city].filter(Boolean).join(', ') || '—' },
    { field: 'contacts', header: 'Contacts', sortable: false, filterable: false, value: (r) => contactsCell(r), render: (r) => contactsCell(r) },
    { field: 'duplicates', header: 'Duplicates', type: 'number', sortable: false, filterable: false, render: (r) => (r.duplicates > 0 ? <StatusChip label={`${r.duplicates} in CRM`} tone="warn" /> : '—') },
    { field: 'missingEvidence', header: 'Missing evidence', type: 'number', sortable: false, filterable: false },
    { field: 'origin', header: 'Origin', type: 'enum', options: Object.entries(ORIGIN).map(([value, label]) => ({ value, label })), filterable: true, render: (r) => ORIGIN[r.origin] ?? r.origin },
    { field: 'status', header: 'Status', type: 'enum', options: Object.entries(STATUS).map(([value, s]) => ({ value, label: s.label })), sortable: true, filterable: true, render: (r) => <StatusChip label={STATUS[r.status].label} tone={STATUS[r.status].tone} /> },
    { field: 'job', header: 'Discovery job', filterable: true, hidden: true },
    { field: 'createdAt', header: 'Created', type: 'datetime', sortable: true, filterable: true },
    {
      field: 'review', header: 'Review', type: 'actions', sortable: false, filterable: false, exportable: false,
      render: (r) => <IconButton size="small" aria-label={`Review ${r.name}`} onClick={() => setOpen(r.id)}>›</IconButton>,
    },
  ], [types]);

  const idsOf = (rows: CandidateRow[]) => rows.map((r) => r.id).slice(0, MAX_PICK);
  const bulkActions = useMemo<BulkAction<CandidateRow>[]>(() => [
    { id: 'approve', label: 'Add to CRM', scopes: ['rows'], keepSelection: true, run: (s) => s.kind === 'rows' && setApproving(idsOf(s.rows)) },
    { id: 'reject', label: 'Reject', destructive: true, scopes: ['rows'], keepSelection: true, run: (s) => s.kind === 'rows' && setRejecting(idsOf(s.rows)) },
  ], []);

  return (
    <Stack spacing={2}>
      {job && (
        <Alert severity="info" action={<Button color="inherit" size="small" onClick={() => { const p = new URLSearchParams(params); p.delete('job'); setParams(p, { replace: true }); }}>Show all candidates</Button>}>
          {`Showing the candidates one discovery found: ${jobLabel(job)}`}
        </Alert>
      )}
      {outcomes && <ApprovalOutcomes result={outcomes} leadHref={leadHref} onClose={() => setOutcomes(null)} />}
      <DataTable<CandidateRow>
        tableId="crm-lead-candidates"
        ariaLabel="Lead candidates"
        columns={columns}
        fetchRows={fetchRows}
        getRowId={(r) => r.id}
        rowLabel={(r) => r.name}
        onRowClick={(r) => setOpen(r.id)}
        defaultSort={{ field: 'createdAt', dir: 'desc' }}
        searchPlaceholder="Search name, city, area, social, website or category"
        externalFilters={externalFilters}
        bulkActions={bulkActions}
        refetchRef={refetch}
        emptyText="No candidates yet. Start a discovery to fill the queue."
        toolbarActions={<Button variant="outlined" onClick={() => setAdding(true)}>Add candidate</Button>}
      />
      <ErrorBoundary resetKey={open} fallback={<Alert severity="error">This candidate could not be shown. Reload to try again.</Alert>}>
      <CandidateDrawer
        org={org}
        id={open}
        reloadKey={reload}
        leadHref={leadHref}
        onClose={() => setOpen(null)}
        onApprove={(id) => setApproving([id])}
        onReject={(id) => setRejecting([id])}
        onMerged={after}
      />
      </ErrorBoundary>
      {approving && (
        <ApproveDialog
          count={approving.length}
          onClose={() => setApproving(null)}
          onApprove={async (allow, note) => {
            const r = await approveCandidates(org, approving, allow, note);
            setApproving(null);
            setOutcomes(r);
            after();
          }}
        />
      )}
      {rejecting && (
        <RejectDialog
          count={rejecting.length}
          onClose={() => setRejecting(null)}
          onReject={async (note) => {
            const r = await rejectCandidates(org, rejecting, note);
            setRejecting(null);
            notifySuccess(`${r.rejected} candidates rejected.`);
            after();
          }}
        />
      )}
      {adding && <AddCandidateDialog org={org} onClose={() => setAdding(false)} onSaved={(r) => { setAdding(false); notifySuccess(`${r.counts.saved} saved, ${r.counts.duplicates} already in the CRM.`); after(); }} />}
    </Stack>
  );
}

/** A person's candidate: checked against the CRM before it is queued. */
export function AddCandidateDialog({ org, onClose, onSaved }: Readonly<{ org: string; onClose: () => void; onSaved: (r: SaveReport) => void }>) {
  const types = useOfferedLeadTypes();
  const [warning, setWarning] = useState('');
  const form = useSchemaForm(candidateSchema, {
    defaultValues: { name: '', leadType: types[0]?.value ?? '', city: '', area: '', category: '', phones: '', emails: '', website: '', socialProfile: '', sourceUrl: '', description: '' },
    onSubmit: async ({ sourceUrl, ...candidate }) => {
      if (!warning) {
        const { phones, emails, website, socialProfile } = candidate;
        const d = await checkDuplicates(org, { phones, emails, website, socialProfile }).catch(() => null);
        if (d && (d.isDuplicate || d.queued.length)) {
          const names = [...d.duplicates.map((x) => `${x.name} (${x.matched})`), ...d.queued.map((x) => `${x.name} (in the queue)`)];
          setWarning(`Already known: ${names.join(', ')}.`);
          return;
        }
      }
      const r = await saveCandidates(org, [{ ...candidate, sources: sourceUrl ? [{ kind: 'manual', url: sourceUrl, title: '', text: '' }] : [] }]);
      if (r.refused.length) throw new Error(r.refused[0].problems.join(' '));
      if (r.alreadyQueued.length) throw new Error(`Already in the queue as ${r.alreadyQueued[0].queuedAs}.`);
      onSaved(r);
    },
  });
  return (
    <FormDialog
      title="Add candidate"
      description="A lead you found yourself. It is checked against the CRM and scored before it joins the queue."
      submitLabel={warning ? 'Add anyway' : 'Add candidate'}
      busyLabel="Adding…"
      form={form}
      onClose={onClose}
    >
      {warning && <Alert severity="warning">{warning}</Alert>}
      <FormText name="name" label="Name" required />
      <FormSelect name="leadType" label="Lead type" options={types} />
      <MoreFields title={t('Location')}>
        <Stack spacing={2.5}>
          <Stack direction="row" spacing={1}><FormText name="city" label="City" /><FormText name="area" label="Area" /></Stack>
          <FormText name="category" label="Category" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Contact')}>
        <Stack spacing={2.5}>
          <FormText name="phones" label="Phones" hint="Up to 5, separated by commas" />
          <FormText name="emails" label="Emails" hint="Up to 5, separated by commas" />
          <FormText name="website" label="Website" />
          <FormText name="socialProfile" label="Social profile" hint="A link or a handle like @name" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Source and notes')}>
        <Stack spacing={2.5}>
          <FormText name="sourceUrl" label="Found on" hint="The public page where you found it" />
          <FormText name="description" label="Description" multiline minRows={2} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
