/**
 * The Note Taker page (`/o/:org/notetaker`): every meeting of the AI portal about a lead, in tabs for Upcoming, Live,
 * Done and Failed with who asked, the lead, the status and where the notes stand; search, a filter on the notes,
 * "only mine", a link to the lead and to the meeting in the AI portal, and "Send a note taker" for any lead.
 */
import { DataTable, errorMessage, notifyError, notifySuccess, request, SectionHeader, StatusChip, usePortal, type DataColumn, type FetchRows } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useCallback, useRef, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { leadPath } from '../../Reminders.tsx';
import { dismissRequest, meetingListPath, type Bucket, type MeetingCounts, type MeetingItem, type MeetingPage } from '../detail/meetingsApi.ts';
import { kindLabel, MeetingStatus, notesLabel, OpenInAi, whenText } from '../detail/meetingParts.tsx';
import { NoteTakerDialog } from '../detail/NoteTakerDialog.tsx';
import { useFind } from '../detail/useFind.ts';
import { listLeads, tableQuery, type LeadRow } from '../api.ts';

const TABS: Array<{ value: Bucket; label: string }> = [
  { value: 'upcoming', label: 'Upcoming' }, { value: 'live', label: 'Live' }, { value: 'completed', label: 'Done' }, { value: 'failed', label: 'Failed' },
];
const NOTES = [{ value: 'all', label: 'All meetings' }, { value: 'pending', label: 'Notes to review' }, { value: 'reviewed', label: 'Notes reviewed' }];

const nameOf = (l: LeadRow) => String(l.values.name || 'lead');

/** Finds the lead a note taker is for. */
function LeadPicker({ onPick, onClose }: Readonly<{ onPick: (lead: { id: string; name: string }) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const [q, setQ] = useState('');
  const find = useCallback(
    (typed: string, signal: AbortSignal) => listLeads(org.slug, tableQuery({ search: typed, page: 1, pageSize: 10, sort: null, filters: [] }, null), signal).then((p) => p.items),
    [org.slug],
  );
  const { found, error } = useFind(q, find);
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="pick-lead-title">
      <DialogTitle id="pick-lead-title">Which lead is the meeting with?</DialogTitle>
      <DialogContent>
        <Stack spacing={1.5} sx={{ pt: 1 }}>
          <TextField label="Search leads" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Name, city, phone or email" autoFocus fullWidth />
          {error && <Typography variant="body2" color="error" role="alert">{error}</Typography>}
          {found?.length === 0 && <Typography variant="body2" color="text.secondary">No lead found.</Typography>}
          {found?.map((l) => (
            <Stack key={l.id} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Typography variant="body2" sx={{ flexGrow: 1 }}>{nameOf(l)}{l.values.city ? ` · ${String(l.values.city)}` : ''}</Typography>
              <Button size="small" onClick={() => onPick({ id: l.id, name: nameOf(l) })} aria-label={`Choose ${nameOf(l)}`}>Choose</Button>
            </Stack>
          ))}
        </Stack>
      </DialogContent>
      <DialogActions><Button onClick={onClose}>Cancel</Button></DialogActions>
    </Dialog>
  );
}

const none: MeetingCounts = { total: 0, upcoming: 0, live: 0, completed: 0, failed: 0, toReview: 0 };

export function NoteTakerPage() {
  const { org } = usePortal();
  const [bucket, setBucket] = useState<Bucket>('upcoming');
  const [notes, setNotes] = useState('all');
  const [mine, setMine] = useState(false);
  const [counts, setCounts] = useState<MeetingCounts>(none);
  const [picking, setPicking] = useState(false);
  const [lead, setLead] = useState<{ id: string; name: string } | null>(null);
  const refetch = useRef<(() => void) | null>(null);

  const fetchRows = useCallback<FetchRows<MeetingItem>>(async (query, signal) => {
    const page = await request<MeetingPage>(meetingListPath(org.slug, { bucket, q: query.search, notes, mine, page: query.page, pageSize: query.pageSize }), { signal });
    setCounts(page.counts);
    return { rows: page.items, total: page.total };
  }, [org.slug, bucket, notes, mine]);

  const remove = async (item: MeetingItem) => {
    try {
      await dismissRequest(org.slug, item.id);
      notifySuccess('The request was removed');
      refetch.current?.();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };

  const columns: DataColumn<MeetingItem>[] = [
    {
      field: 'title', header: 'Meeting', hideable: false, minWidth: 200, sortable: false, filterable: false,
      render: (m) => (
        <Stack spacing={0.25}>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{m.title || 'Meeting'}</Typography>
          <Typography variant="caption" color="text.secondary">{[whenText(m), kindLabel(m.use)].filter(Boolean).join(' · ')}</Typography>
          {m.error && <Typography variant="caption" color="error">{m.error}</Typography>}
        </Stack>
      ),
    },
    { field: 'lead', header: 'Lead', sortable: false, filterable: false, render: (m) => <RouterLink to={leadPath(org.slug, m.lead.id)} data-stop-row-click>{m.lead.name || 'Lead'}</RouterLink> },
    { field: 'status', header: 'Status', sortable: false, filterable: false, render: (m) => <MeetingStatus item={m} /> },
    { field: 'askedBy', header: 'Asked by', sortable: false, filterable: false, render: (m) => m.askedBy },
    { field: 'notes', header: 'Notes', sortable: false, filterable: false, render: (m) => <StatusChip label={notesLabel(m).label} tone={notesLabel(m).tone} /> },
    {
      field: 'actions', header: 'Actions', type: 'actions', render: (m) => (
        <Stack direction="row" data-stop-row-click>
          <Button size="small" component={RouterLink} to={leadPath(org.slug, m.lead.id)}>Open lead</Button>
          <OpenInAi item={m} />
          {m.kind === 'request' && (m.status === 'failed' || m.stale) && <Button size="small" color="error" onClick={() => void remove(m)}>Remove</Button>}
        </Stack>
      ),
    },
  ];

  return (
    <Stack spacing={2}>
      <SectionHeader
        title="Note Taker"
        description="The meetings the AI portal's note taker joins for your leads: who asked, how each went and whether its notes were reviewed."
        actions={<Button variant="contained" color="inherit" onClick={() => setPicking(true)}>Send a note taker</Button>}
      />
      <Tabs value={bucket} onChange={(_, v: Bucket) => setBucket(v)} aria-label="Meetings">
        {TABS.map((t) => <Tab key={t.value} value={t.value} label={`${t.label} (${counts[t.value]})`} />)}
      </Tabs>
      <Stack direction="row" spacing={2} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
        <TextField select size="small" label="Notes" value={notes} onChange={(e) => setNotes(e.target.value)} sx={{ minWidth: 200 }}>
          {NOTES.map((n) => <MenuItem key={n.value} value={n.value}>{n.label}</MenuItem>)}
        </TextField>
        <FormControlLabel control={<Switch checked={mine} onChange={(e) => setMine(e.target.checked)} />} label="Only the ones I asked for" />
      </Stack>
      <DataTable<MeetingItem>
        tableId="crm-notetaker"
        ariaLabel="Meetings"
        columns={columns}
        fetchRows={fetchRows}
        getRowId={(m) => `${m.kind}-${m.id}`}
        refetchRef={refetch}
        savedViews={false}
        aiSearch={false}
        exportFormats={[]}
        searchPlaceholder="Search the title, the lead or who asked"
        emptyText="No meetings here."
      />
      {picking && <LeadPicker onClose={() => setPicking(false)} onPick={(l) => { setPicking(false); setLead(l); }} />}
      {lead && <NoteTakerDialog leadId={lead.id} leadName={lead.name} onClose={() => setLead(null)} onSent={() => { setLead(null); refetch.current?.(); }} />}
    </Stack>
  );
}
