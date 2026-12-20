/** Contests: every quiz, poll, vote, rating and draw, a calendar of their days, and the organization's own templates. */
import { canManage, DataTable, EventCalendar, SectionHeader, UrlTabs, useApi, useConfirm, useParam, usePortal, type CalEvent, type DataColumn } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { choices, Empty, Loading, Problem, Status, useRun } from '../common.tsx';
import { contestsPath, KINDS, newContest, publicLink, removeTemplate, shownState, templatesPath, type Contest, type ContestInput, type Template } from './api.ts';
import { ContestDialog } from './ContestDialog.tsx';
import { ContestPage } from './ContestPage.tsx';

const STATES = choices({ draft: 'Draft', waiting: 'Waiting for approval', scheduled: 'Scheduled', live: 'Live', paused: 'Paused', ended: 'Ended', cancelled: 'Cancelled', archived: 'Archived' });
const COLUMNS: DataColumn<Contest>[] = [
  { field: 'name', header: 'Name', hideable: false },
  { field: 'kind', header: 'What it is', type: 'enum', options: choices(KINDS) },
  { field: 'state', header: 'State', type: 'enum', options: STATES, render: (c) => <Status value={shownState(c.state)} /> },
  { field: 'startsAt', header: 'Opens', type: 'datetime' },
  { field: 'endsAt', header: 'Closes', type: 'datetime' },
  { field: 'entries', header: 'People', type: 'number', align: 'right' },
  { field: 'published', header: 'Winners published', type: 'boolean', value: (c) => c.published !== null },
];

/** The first and last days, for the calendar. */
export const daysOf = (items: Contest[]): CalEvent[] => items.flatMap((c) => [
  ...(c.startsAt ? [{ id: `${c.id} from`, title: `${c.name} opens`, start: c.startsAt, done: c.state !== 'scheduled' }] : []),
  ...(c.endsAt ? [{ id: `${c.id} until`, title: `${c.name} closes`, start: c.endsAt, done: c.state === 'ended' }] : []),
]);

export function Contests({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const list = useApi<{ items: Contest[] }>(contestsPath(org.slug));
  const [open, setOpen] = useParam('contest');
  const [adding, setAdding] = useState<ContestInput | null>(null);
  if (open) {
    return (
      <ContestPage
        key={open}
        id={open}
        onOpen={setOpen}
        onBack={() => {
          setOpen(null);
          list.reload();
        }}
      />
    );
  }
  const items = list.data?.items;
  const waiting = list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Quizzes, polls, votes, ratings and prize draws on a public page, one entry for each person."
        actions={<Button variant="contained" onClick={() => setAdding(newContest())}>New contest</Button>}
      />
      <Typography variant="body2">Everybody finds the listed ones at <Link href={publicLink(org.slug)} target="_blank" rel="noopener">{publicLink(org.slug)}</Link></Typography>
      <UrlTabs
        label="Contest pages"
        items={[
          {
            value: 'contests', label: 'Contests', content: items ? (
              <DataTable tableId="contests" ariaLabel="Contests" columns={COLUMNS} rows={items} getRowId={(c) => c.id} rowLabel={(c) => c.name} onRowClick={(c) => setOpen(c.id)} emptyText="No contests yet. Start with one that is ready and change its words." />
            ) : waiting,
          },
          { value: 'calendar', label: 'Calendar', content: items ? <EventCalendar events={daysOf(items)} onEventClick={(e) => setOpen(e.id.split(' ')[0]!)} /> : waiting },
          { value: 'templates', label: 'Templates', content: <Templates onUse={setAdding} /> },
        ]}
      />
      {adding && (
        <ContestDialog
          start={adding}
          onClose={() => setAdding(null)}
          onDone={(c) => {
            setAdding(null);
            setOpen(c!.id);
          }}
        />
      )}
    </Stack>
  );
}

function Templates({ onUse }: Readonly<{ onUse: (c: ContestInput) => void }>) {
  const { org, session } = usePortal();
  const list = useApi<{ items: Template[] }>(templatesPath(org.slug));
  const [editing, setEditing] = useState<Template | null>(null);
  const confirm = useConfirm();
  const [busy, run] = useRun();
  if (!list.data) return list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  const remove = async (t: Template) => {
    if (!(await confirm({ title: `Delete ${t.name}?`, message: 'Contests made from it stay.', confirmLabel: 'Delete', destructive: true }))) return;
    if (await run(() => removeTemplate(org.slug, t.id), 'Template deleted.')) list.reload();
  };
  return (
    <Stack spacing={1.5}>
      <div><Button variant="outlined" color="inherit" onClick={() => setEditing({ id: '', name: '', contest: newContest() })}>New template</Button></div>
      {list.data.items.length === 0 && <Empty>No templates of your own yet. Make one here, or keep a contest as a template from its page.</Empty>}
      {list.data.items.map((t) => (
        <Stack key={t.id} direction="row" useFlexGap spacing={1} role="group" aria-label={t.name} sx={{ alignItems: 'center', flexWrap: 'wrap', borderTop: 1, borderColor: 'divider', pt: 1 }}>
          <Typography sx={{ flexGrow: 1, minWidth: 160, overflowWrap: 'anywhere' }}>{t.name} <Typography component="span" variant="body2" color="text.secondary">{KINDS[t.contest.kind]}</Typography></Typography>
          <Button onClick={() => onUse(t.contest)}>Use</Button>
          <Button color="inherit" onClick={() => setEditing(t)}>Edit</Button>
          {canManage(session, org) && <Button color="error" disabled={busy} onClick={() => void remove(t)}>Delete</Button>}
        </Stack>
      ))}
      {editing && (
        <ContestDialog
          template={editing}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            list.reload();
          }}
        />
      )}
    </Stack>
  );
}
