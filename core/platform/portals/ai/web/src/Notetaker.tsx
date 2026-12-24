import { DataTable, SectionHeader, sectionPath, usePolling, usePortal, useTabParam, type ColumnFilter, type DataColumn, type FetchRows } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import { useCallback, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { count, OpenName, useIsAdmin, useOpened } from './common.tsx';
import { MeetingDialog } from './meetingForms.tsx';
import { NotetakerDetail } from './NotetakerDetail.tsx';
import { readMeetings, type Counts, type Meeting } from './notetakerApi.ts';
import { lengthOf, MeetingStatus, NotesStatus, useNotetakerOptions } from './notetakerParts.tsx';

const TABS = [
  { value: 'upcoming', label: 'Upcoming' }, { value: 'live', label: 'Live' }, { value: 'completed', label: 'Completed' }, { value: 'failed', label: 'Failed' },
] as const;

const SCOPES = [{ value: 'all', label: 'All I can see' }, { value: 'mine', label: 'Mine' }, { value: 'shared', label: 'Shared with me' }] as const;

const EMPTY: Record<(typeof TABS)[number]['value'], string> = {
  upcoming: 'No meetings are waiting. Schedule one and the note taker joins it.',
  live: 'No meeting is being recorded right now.',
  completed: 'No meeting has been written up yet.',
  failed: 'Nothing has failed or been cancelled.',
};

function List({ title, onOpen }: Readonly<{ title: string; onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const admin = useIsAdmin();
  const navigate = useNavigate();
  const options = useNotetakerOptions();
  const tab = useTabParam(TABS, 'upcoming', 'list');
  const [counts, setCounts] = useState<Counts>({ upcoming: 0, live: 0, completed: 0, failed: 0 });
  const [booking, setBooking] = useState(false);
  const [scope, setScope] = useState<(typeof SCOPES)[number]['value']>('all');
  const refetch = useRef<(() => void) | null>(null);
  // A meeting that is being recorded changes quickly: its tab reads itself again.
  usePolling(() => refetch.current!(), { intervalMs: 5000, enabled: tab.value === 'live' });
  const fetchRows = useCallback<FetchRows<Meeting>>(async (t, signal) => {
    const chosen = Object.fromEntries(t.filters.map((f) => [f.field, f.value!]));
    const page = await readMeetings(org.slug, { ...chosen, q: t.search, page: t.page - 1, pageSize: t.pageSize }, signal);
    setCounts(page.counts);
    return { rows: page.items, total: page.total };
  }, [org.slug]);
  const filters: ColumnFilter[] = [{ field: 'bucket', op: 'eq', value: tab.value }, ...(scope === 'all' ? [] : [{ field: 'scope', op: 'eq' as const, value: scope }])];
  const columns: DataColumn<Meeting>[] = [
    {
      field: 'title', header: 'Meeting', hideable: false, minWidth: 220,
      render: (m: Meeting) => <OpenName name={m.title} hint={m.sharedWithMe ? `Shared by ${m.owner}` : m.linked ? `About ${m.linked.label || m.linked.id}` : m.hasLink ? undefined : 'Words only'} onOpen={() => onOpen(m.id)} />,
    },
    { field: 'status', header: 'Status', render: (m: Meeting) => <MeetingStatus status={m.status} /> },
    { field: 'scheduledAt', header: 'When', type: 'datetime' as const },
    { field: 'durationSeconds', header: 'Length', value: (m: Meeting) => lengthOf(m.durationSeconds) },
    { field: 'notesStatus', header: 'Notes', render: (m: Meeting) => <NotesStatus status={m.notesStatus} /> },
    { field: 'owner', header: 'Booked by' },
    { field: 'use', header: 'Kind', hidden: true },
    { field: 'language', header: 'Language', hidden: true },
  ].map((c): DataColumn<Meeting> => ({ sortable: false, filterable: false, ...c }));
  const found = options.data;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Schedule a Google Meet and the note taker joins it, listens and writes the notes. Or give it the words of a meeting that is over."
        actions={(
          <Stack direction="row" sx={{ gap: 1 }}>
            {admin && <Button color="inherit" onClick={() => navigate(sectionPath(org.slug, 'notetaker-settings'))}>Settings</Button>}
            <Button variant="contained" disabled={!found?.enabled} onClick={() => setBooking(true)}>Schedule a meeting</Button>
          </Stack>
        )}
      />
      {found && !found.enabled && <Alert severity="warning">{`The note taker is switched off for this organization.${admin ? ' Turn it on in Settings.' : ' Ask an owner or admin to turn it on.'}`}</Alert>}
      {found && !found.workerConfigured && <Alert severity="info">The recording service is not connected yet, so meetings wait to join. You can still give the note taker the words of a meeting that is over.</Alert>}
      <Tabs value={tab.value} onChange={(_, v: string) => tab.onChange(v)} variant="scrollable" allowScrollButtonsMobile aria-label="Which meetings">
        {TABS.map((t) => <Tab key={t.value} value={t.value} label={`${t.label} (${count(counts[t.value])})`} />)}
      </Tabs>
      <ToggleButtonGroup exclusive size="small" value={scope} onChange={(_, v: typeof scope | null) => v && setScope(v)} aria-label="Whose meetings" sx={{ alignSelf: 'flex-start' }}>
        {SCOPES.map((s) => <ToggleButton key={s.value} value={s.value}>{s.label}</ToggleButton>)}
      </ToggleButtonGroup>
      <DataTable<Meeting>
        tableId="ai.meetings" ariaLabel="Meetings" columns={columns} fetchRows={fetchRows} externalFilters={filters} refetchRef={refetch} getRowId={(m) => m.id} rowLabel={(m) => m.title}
        onRowClick={(m) => onOpen(m.id)} searchPlaceholder="Name of the meeting or the person" emptyText={EMPTY[tab.value as keyof typeof EMPTY]}
      />
      {booking && <MeetingDialog options={found!} onClose={() => setBooking(false)} onDone={(m) => { setBooking(false); onOpen(m.id); }} />}
    </Stack>
  );
}

/** Meetings the note taker joins or was given the words of: scheduled, live, written up and failed; one meeting opens on its own page. */
export function Notetaker({ title }: Readonly<{ title: string }>) {
  const [open, setOpen] = useOpened('meeting');
  return open ? <NotetakerDetail key={open} id={open} onOpen={setOpen} /> : <List title={title} onOpen={setOpen} />;
}
