/**
 * Approvals: requests from people and portals waiting for an owner or admin. Anyone may ask and take back what still
 * waits. Open one to read its details and approve or deny it; a denial needs a reason. Nobody decides their own
 * request, and a request is decided once. A request of another portal can name a change of access: approving it makes
 * that change on its day, and until then an owner or admin can take it back.
 */
import {
  fileUrl, formatDate, formatDateTime, FormDialog, FormField, FormRecordInput, FormText, KeyValues, ModuleDataTable, notifySuccess, recordSchema, SectionHeader, StatusChip,
  useChoices, usePortal, useSchemaForm, type ColumnFilter, type DataColumn, type PortalRecord, type Tone,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useMemo, useRef, useState } from 'react';
import { cancelAccess, decideApproval, details, files, list, pageIn, raiseApproval, str, withdrawApproval, type Decision } from './api.ts';
import { useManager } from './common.tsx';
import { WhyDialog } from './MemberDialogs.tsx';
import { roleLabel, useModule, usePortalNames } from './people.tsx';
import { decisionSchema } from './schemas.ts';

const STATUS: Record<string, { label: string; tone: Tone }> = {
  pending: { label: 'Pending', tone: 'warn' },
  approved: { label: 'Approved', tone: 'good' },
  denied: { label: 'Denied', tone: 'bad' },
  withdrawn: { label: 'Taken back', tone: 'neutral' },
};

/** What became of an approved change of access, in words and as the colour of the note. */
const CHANGE: Record<string, { text: (day: string) => string; severity: 'info' | 'success' | 'warning' }> = {
  planned: { text: (day) => (day ? `Their access changes on ${day}.` : 'Their access changes in a few minutes.'), severity: 'info' },
  asked: { text: () => 'Their access is being changed.', severity: 'info' },
  done: { text: () => 'Their access was changed.', severity: 'success' },
  refused: { text: () => 'Their access was not changed.', severity: 'warning' },
  cancelled: { text: () => 'This change was taken back. Their access stays as it is.', severity: 'warning' },
};

const askedBy = (r: PortalRecord) => str(r.values.requestedBy) || r.createdBy;

function Status({ value }: Readonly<{ value: unknown }>) {
  const s = STATUS[str(value) || 'pending'];
  return s ? <StatusChip label={s.label} tone={s.tone} /> : <StatusChip label={str(value)} />;
}

/** The table's own cells: the status is filtered by the buttons above, and a request always has someone who asked. */
const CELLS: Record<string, Partial<DataColumn<PortalRecord>>> = {
  status: { filterable: false, render: (r) => <Status value={r.values.status} /> },
  requestedBy: { render: (r) => askedBy(r) },
};
const columnsOf = (all: DataColumn<PortalRecord>[]): DataColumn<PortalRecord>[] => [
  ...all.filter((c) => c.field !== 'updatedAt').map((c) => ({ ...c, ...CELLS[c.field] })),
  { field: 'createdAt', header: 'Asked', type: 'datetime', filterable: false },
];

export function Approvals({ title }: Readonly<{ title: string }>) {
  const manager = useManager();
  const [status, setStatus] = useState('pending');
  const filters = useMemo<ColumnFilter[]>(() => (status === 'all' ? [] : [{ field: 'status', op: 'eq', value: status }]), [status]);
  const reload = useRef<(() => void) | null>(null);
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const [asking, setAsking] = useState(false);
  const done = () => {
    setOpen(null);
    setAsking(false);
    reload.current!();
  };

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Requests that need an owner or admin to say yes or no."
        actions={<Button variant="contained" color="inherit" onClick={() => setAsking(true)}>New request</Button>}
      />
      {!manager && <Alert severity="info">You see the requests you made. An owner or admin answers them.</Alert>}
      <ToggleButtonGroup exclusive size="small" value={status} onChange={(_, v: string | null) => v && setStatus(v)} aria-label="Show">
        <ToggleButton value="pending">Pending</ToggleButton>
        <ToggleButton value="approved">Approved</ToggleButton>
        <ToggleButton value="denied">Denied</ToggleButton>
        <ToggleButton value="withdrawn">Taken back</ToggleButton>
        <ToggleButton value="all">All</ToggleButton>
      </ToggleButtonGroup>
      <ModuleDataTable
        module={useModule('approvals')}
        tableId="admin-approvals"
        ariaLabel="Requests"
        columns={columnsOf}
        externalFilters={filters}
        refetchRef={reload}
        onRowClick={setOpen}
        searchPlaceholder="Search requests"
        emptyText={status === 'pending' ? 'Nothing is waiting for a decision.' : 'No requests here.'}
      />
      {open && <ReviewDialog approval={open} canDecide={manager} onClose={() => setOpen(null)} onDone={done} />}
      {asking && <RequestDialog onClose={() => setAsking(false)} onDone={done} />}
    </Stack>
  );
}

/** What someone fills in to ask; the server adds who asked and that it waits. */
const ASKED = ['title', 'type', 'summary', 'details', 'dueDate', 'attachment'];

/** Asks the owners and admins for something. Access to portals has its own form, on the Members page. */
function RequestDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const types = useChoices('approvals', 'type');
  const fields = useModule('approvals').fields.filter((f) => ASKED.includes(f.key));
  const [schema] = useState(() => recordSchema(fields));
  const form = useSchemaForm(schema, {
    defaultValues: Object.fromEntries(fields.map((f) => [f.key, f.type === 'file' ? [] : f.key === 'type' ? types.initial('other') : ''])),
    onSubmit: async (values) => {
      await raiseApproval(org.slug, Object.fromEntries(Object.entries(values).filter(([, v]) => v !== null)));
      notifySuccess('Request sent.');
      onDone();
    },
  });
  return (
    <FormDialog
      title="New request"
      description="An owner or admin answers it, and you get an email. To open more portals, ask on the Members page."
      submitLabel="Send request"
      busyLabel="Sending…"
      form={form}
      onClose={onClose}
    >
      {fields.map((f) => <FormRecordInput key={f.key} field={f} module="approvals" />)}
    </FormDialog>
  );
}

export function ReviewDialog({ approval, canDecide, onClose, onDone }: Readonly<{ approval: PortalRecord; canDecide: boolean; onClose: () => void; onDone: () => void }>) {
  const { org, session } = usePortal();
  const types = useChoices('approvals', 'type');
  const changes = useChoices('approvals', 'accessAction');
  const portalNames = usePortalNames();
  const [takingBack, setTakingBack] = useState(false);
  const form = useSchemaForm(decisionSchema, {
    defaultValues: { decision: 'approve', notes: '' },
    onSubmit: async ({ decision, notes }) => {
      await decideApproval(org.slug, approval, decision, notes);
      onDone();
    },
  });
  const deny = form.watch('decision') === 'deny';
  const v = approval.values;
  const pending = (str(v.status) || 'pending') === 'pending';
  const me = session.user.email.toLowerCase();
  const own = str(v.requestedBy).toLowerCase() === me;
  const changing = str(v.accessAction) !== '';
  const aboutMe = changing && str(v.subjectEmail).toLowerCase() === me;
  const day = str(v.dueDate) && formatDate(str(v.dueDate));
  const change = CHANGE[str(v.accessStatus)];
  const lines = details(v.details);
  const attachments = files(v.attachment);
  const portal = session.apps.find((a) => a.id === v.sourcePortal);
  const page = pageIn(portal?.url, v.link);

  const facts: Array<[string, string]> = [
    ['Type', types.label(v.type)],
    ['Asked by', askedBy(approval)],
    ['Asked on', formatDateTime(approval.createdAt)],
  ];
  if (str(v.sourcePortal)) facts.push(['From portal', portalNames([str(v.sourcePortal)])]);
  if (str(v.subjectName) || str(v.subjectEmail)) facts.push(['About', [str(v.subjectName), str(v.subjectEmail)].filter(Boolean).join(' · ')]);
  if (list(v.portals).length > 0) facts.push(['Portals asked for', portalNames(list(v.portals))]);
  if (changing) {
    facts.push(['Change of access', changes.label(v.accessAction)]);
    if (str(v.accessRole)) facts.push(['Role they get', roleLabel(str(v.accessRole))]);
    if (list(v.accessPortals).length > 0) facts.push(['Portals they get', portalNames(list(v.accessPortals))]);
    facts.push(['Happens', day || 'As soon as it is approved']);
  } else if (day) facts.push(['Due', day]);
  if (!pending) {
    if (str(v.reviewedBy)) facts.push(['Reviewed by', str(v.reviewedBy)]);
    if (str(v.reviewedAt)) facts.push(['Reviewed on', formatDateTime(str(v.reviewedAt))]);
  }

  const body = (
    <>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <Status value={v.status} />
      </Stack>
      <KeyValues items={facts} />
      {str(v.summary) && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{str(v.summary)}</Typography>}
      {lines.length > 0 && <KeyValues columns={1} items={lines.map(([label, value]) => [label || 'Note', value])} />}
      {page && <Link href={page} target="_blank" rel="noreferrer">{`Open it in ${portal!.name}`}</Link>}
      {attachments.length > 0 && (
        <Stack spacing={0.5}>
          {attachments.map((f) => <Link key={f.id} href={fileUrl(org.slug, f.id)} target="_blank" rel="noreferrer">{f.name}</Link>)}
        </Stack>
      )}
      {!pending && str(v.reviewNotes) && <Alert severity={v.status === 'denied' ? 'warning' : 'success'}>{str(v.reviewNotes)}</Alert>}
      {change && <Alert severity={change.severity}>{[change.text(day), str(v.accessAnswer)].filter(Boolean).join(' ')}</Alert>}
    </>
  );

  if (takingBack) {
    return (
      <WhyDialog
        title="Take back this change"
        description={`The access of ${str(v.subjectEmail)} stays as it is. The request stays approved.`}
        submitLabel="Take it back"
        danger
        done="Change taken back."
        onSubmit={(reason) => cancelAccess(org.slug, approval.id, reason)}
        onClose={() => setTakingBack(false)}
        onDone={onDone}
      />
    );
  }

  if (pending && own) {
    return (
      <FormDialog
        title={str(v.title)}
        submitLabel="Take it back"
        busyLabel="Taking it back…"
        danger
        onClose={onClose}
        onSubmit={async () => {
          await withdrawApproval(org.slug, approval);
          notifySuccess('Request taken back.');
          onDone();
        }}
      >
        {body}
        {canDecide && <Alert severity="info">You cannot approve your own request. Another admin has to review it.</Alert>}
      </FormDialog>
    );
  }

  if (!pending || !canDecide || aboutMe) {
    return (
      <FormDialog title={str(v.title)} submitLabel="Close" onClose={onClose} onSubmit={onClose}>
        {body}
        {pending && aboutMe && <Alert severity="info">This request is about your own access. Another owner or admin has to decide it.</Alert>}
        {canDecide && !aboutMe && v.accessStatus === 'planned' && (
          <Button variant="outlined" color="inherit" onClick={() => setTakingBack(true)} sx={{ alignSelf: 'flex-start', minHeight: 44 }}>Take this change back</Button>
        )}
      </FormDialog>
    );
  }

  return (
    <FormDialog
      title={str(v.title)}
      submitLabel={deny ? 'Deny request' : 'Approve request'}
      busyLabel={deny ? 'Denying…' : 'Approving…'}
      danger={deny}
      form={form}
      onClose={onClose}
    >
      {body}
      {changing && <Alert severity="info">{day ? `When you approve it, their access changes on ${day}.` : 'When you approve it, their access changes right away.'}</Alert>}
      <FormField<Decision> name="decision">
        {({ value, onChange }) => (
          <ToggleButtonGroup exclusive value={value} onChange={(_, d: Decision | null) => d && onChange(d)} aria-label="Decision">
            <ToggleButton value="approve">Approve</ToggleButton>
            <ToggleButton value="deny">Deny</ToggleButton>
          </ToggleButtonGroup>
        )}
      </FormField>
      <FormText name="notes" label={deny ? 'Reason' : 'Notes (optional)'} hint="The requester sees this, also in the email." multiline minRows={2} />
    </FormDialog>
  );
}
