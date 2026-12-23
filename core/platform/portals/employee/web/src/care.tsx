/** Announcements, what HR keeps on record for me, the joining and leaving checklists, and my attendance. */
import {
  Card, dates, FormDialog, FormSelect, FormText, formatDate, KeyValues, MonthCalendar, SectionHeader, StatusChip, useApi, useChoices, useParam, usePortal, useSchemaForm,
  type CalendarEvent, type PortalRecord,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { mePath, minePath, num, str, type Mine } from './api.ts';
import { daysText, Empty, HALF_DAYS, Loaded, Said, tried } from './common.tsx';
import { attendancePath, checklistsPath, markToday, newsPath, tickStep, type AttendanceMonth, type Checklist, type ChecklistPage, type News, type Step, type TeamStep } from './people.ts';
import { attendanceSchema } from './peopleSchemas.ts';

type Page = Readonly<{ title: string }>;

// ---- Announcements ----

export function Announcements({ title }: Page) {
  const { org } = usePortal();
  const state = useApi<{ items: News[] }>(newsPath(org.slug));
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="News from the organization, pinned ones first." />
      <Loaded state={state}>
        {({ items }) => items.length === 0 ? <Empty>No announcements yet.</Empty> : (
          <Stack spacing={1.5}>
            {items.map((n) => (
              <Card key={n.id} title={n.title} action={n.pinned && <StatusChip label="Pinned" tone="info" />}>
                <Typography variant="caption" color="text.secondary">{[n.category, n.date && formatDate(n.date), n.author, n.until && `until ${formatDate(n.until)}`].filter(Boolean).join(' · ')}</Typography>
                <Said>{n.body}</Said>
              </Card>
            ))}
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}

// ---- Documents, benefits, equipment ----

const AREAS = [
  ['document', 'Documents', 'HR keeps no documents for you here yet.'],
  ['benefit', 'Benefits', 'You are not enrolled in a benefit yet.'],
  ['equipment', 'Equipment', 'You have nothing on loan.'],
] as const;

/** How an end date reads: nothing, "ends", or "ended". */
function Ending({ on, today }: Readonly<{ on: string; today: string }>) {
  if (!on) return null;
  if (on < today) return <StatusChip tone="bad" label="Ended" />;
  return on <= dates.addDays(today, 30) ? <StatusChip tone="warn" label="Ends soon" /> : null;
}

function OnRecord({ record, kind, today }: Readonly<{ record: PortalRecord; kind: string; today: string }>) {
  const { org } = usePortal();
  const v = record.values;
  const day = (key: string) => (str(v[key]) ? formatDate(str(v[key])) : null);
  return (
    <Stack component="li" spacing={1}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
        <Typography variant="subtitle2" component="h3">{str(v.title)}</Typography>
        <Ending on={str(v.expiresOn)} today={today} />
      </Stack>
      <KeyValues columns={3} items={[
        ['Kind', kind], ['Provider', str(v.provider)], ['Number', str(v.reference)], ['Covers', str(v.coverage)], ['From', day('issuedOn')],
        v.area === 'equipment' ? ['Given back', day('returnedOn')] : ['Until', day('expiresOn')],
      ]} />
      <Said label="Note">{v.note}</Said>
      {str(v.fileLink) && <Link variant="body2" href={`${mePath(org.slug)}/documents/${encodeURIComponent(record.id)}/file`} target="_blank" rel="noreferrer">{`Open the file of ${str(v.title)}`}</Link>}
      {str(v.link) && <Link variant="body2" href={str(v.link)} target="_blank" rel="noreferrer">{`Open the page of ${str(v.title)}`}</Link>}
    </Stack>
  );
}

export function Records({ title }: Page) {
  const { org } = usePortal();
  const kinds = useChoices('documents', 'kind');
  const state = useApi<Mine>(minePath(org.slug, 'documents'));
  const today = dates.todayKey();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What HR keeps on record for you. Ask HR with a request when something is wrong or missing." />
      <Loaded state={state}>
        {({ items }) => (
          <Stack spacing={2}>
            {AREAS.map(([area, name, empty]) => {
              const own = items.filter((d) => d.values.area === area);
              return (
                <Card key={area} title={name}>
                  {own.length === 0 ? <Empty>{empty}</Empty> : (
                    <Stack component="ul" spacing={3} sx={{ m: 0, p: 0, listStyle: 'none' }}>
                      {own.map((d) => <OnRecord key={d.id} record={d} kind={kinds.label(d.values.kind)} today={today} />)}
                    </Stack>
                  )}
                </Card>
              );
            })}
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}

// ---- Joining and leaving ----

const OWNER: Record<string, string> = { hr: 'HR', it: 'IT', manager: 'Your manager', employee: 'You' };

function StepLine({ step, today, busy, onTick }: Readonly<{ step: Step; today: string; busy: boolean; onTick: (done: boolean) => void }>) {
  const when = step.done ? 'done' : `due ${formatDate(step.due)}`;
  return (
    <Stack component="li" direction="row" spacing={1} sx={{ alignItems: 'center', justifyContent: 'space-between' }}>
      <div>
        <FormControlLabel label={step.label} control={<Checkbox size="small" checked={step.done} disabled={busy || step.owner !== 'employee'} onChange={(e) => onTick(e.target.checked)} />} />
        <Typography variant="caption" color="text.secondary" component="div" sx={{ pl: 4 }}>{`${OWNER[step.owner] ?? step.owner} · ${when}`}</Typography>
        {step.note && <Typography variant="body2" sx={{ pl: 4 }}>{step.note}</Typography>}
      </div>
      {!step.done && step.due < today && <StatusChip tone="bad" label="Late" />}
    </Stack>
  );
}

/** Steps that a manager does for someone of the team, each with its button. */
export function TeamSteps({ steps, onDone }: Readonly<{ steps: TeamStep[]; onDone: () => void }>) {
  const { org } = usePortal();
  const [busy, setBusy] = useState(false);
  const finish = async (s: TeamStep) => {
    setBusy(true);
    if (await tried(() => tickStep(org.slug, s.checklist, s.key, true))) onDone();
    setBusy(false);
  };
  return (
    <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
      {steps.map((s) => (
        <Stack key={`${s.checklist}-${s.key}`} component="li" direction="row" spacing={1} sx={{ alignItems: 'center', justifyContent: 'space-between' }}>
          <div>
            <Typography variant="body2">{s.label}</Typography>
            <Typography variant="caption" color={s.late ? 'error' : 'text.secondary'}>{`For ${s.employeeName ?? s.title} · ${s.late ? 'was due' : 'due'} ${formatDate(s.due)}`}</Typography>
          </div>
          <Button size="small" color="inherit" variant="outlined" disabled={busy} aria-label={`Done: ${s.label}`} onClick={() => void finish(s)}>Done</Button>
        </Stack>
      ))}
    </Stack>
  );
}

const EXIT_STAGE: Record<string, string> = {
  resigned: 'Waits for approval', approved: 'Approved', notice: 'Serving notice', clearance: 'Clearance', settlement: 'Final settlement', exited: 'Finished',
};

export function Checklists({ title }: Page) {
  const { org } = usePortal();
  const state = useApi<ChecklistPage>(checklistsPath(org.slug));
  const [busy, setBusy] = useState(false);
  const tick = async (list: Checklist, step: Step, done: boolean) => {
    setBusy(true);
    if (await tried(() => tickStep(org.slug, list.id, step.key, done))) state.reload();
    setBusy(false);
  };
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What is to do when you join or leave. Tick your own steps; HR, IT and your manager do theirs." />
      <Loaded state={state}>
        {(p) => (
          <Stack spacing={2}>
            {p.leaving && (
              <Alert severity="info">
                {`Your last day is ${formatDate(p.leaving.lastDay)} (${daysText(p.leaving.daysLeft)} left).`}
                {p.held.length > 0 && ` Please give back: ${p.held.join(', ')}.`}
              </Alert>
            )}
            {p.exit && (
              <Card title="Your exit">
                <KeyValues columns={3} items={[['Stage', EXIT_STAGE[p.exit.stage]], ['Resigned on', p.exit.resignedOn && formatDate(p.exit.resignedOn)], ['Last working day', p.exit.lastDay ? formatDate(p.exit.lastDay) : 'HR sets it when it approves']]} />
              </Card>
            )}
            {p.items.length === 0 && <Empty>You have no checklist.</Empty>}
            {p.items.map((c) => (
              <Card key={c.id} title={c.title} action={<Typography variant="body2">{`${c.done} of ${c.total}`}</Typography>}>
                <Stack component="ul" spacing={1} aria-label={`Steps of ${c.title}`} sx={{ m: 0, p: 0, listStyle: 'none' }}>
                  {c.steps.map((s) => <StepLine key={s.key} step={s} today={p.today} busy={busy} onTick={(done) => void tick(c, s, done)} />)}
                </Stack>
              </Card>
            ))}
            {p.team.length > 0 && <Card title="For your team"><TeamSteps steps={p.team} onDone={state.reload} /></Card>}
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}

// ---- Attendance ----

const MARKED_BY: Record<string, string> = { hr: 'HR', employee: 'you', tracker: 'the time tracker' };

/** Marks, leave and holidays of the month for the calendar. */
export function attendanceEvents(m: AttendanceMonth, markOf: (v: unknown) => string, leaveOf: (v: unknown) => string): CalendarEvent[] {
  const marks = m.marks.map((r): CalendarEvent => {
    const on = str(r.values.day);
    const hours = num(r.values.hours) === null ? '' : `, ${num(r.values.hours)} hours`;
    return { id: r.id, from: on, to: on, title: `${markOf(r.values.status)}${hours}`, tone: r.values.status === 'absent' ? 'warning' : 'accent' };
  });
  const leave = m.leave.map((l): CalendarEvent => ({
    id: `leave-${l.from}`, from: l.from, to: l.to, title: `${leaveOf(l.leaveType) || 'Leave'}${l.halfDay ? `, ${HALF_DAYS[l.halfDay]?.toLowerCase() ?? l.halfDay}` : ''}`, tone: 'violet',
  }));
  return [...m.holidays.map((h): CalendarEvent => ({ id: `holiday-${h.date}`, from: h.date, to: h.date, title: h.name, tone: 'success' })), ...leave, ...marks];
}

function MarkDialog({ month, onClose, onDone }: Readonly<{ month: AttendanceMonth; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(attendanceSchema, {
    defaultValues: { status: str(month.now?.values.status) || (month.choices[0]?.value ?? ''), note: str(month.now?.values.note) },
    onSubmit: async (values) => {
      await markToday(org.slug, values);
      onDone();
    },
  });
  return (
    <FormDialog title="Mark today" description={formatDate(month.today)} submitLabel="Save" busyLabel="Saving…" form={form} onClose={onClose}>
      <FormSelect name="status" label="Today I am" required options={month.choices} />
      <FormText name="note" label="Note" multiline minRows={2} />
    </FormDialog>
  );
}

export function Attendance({ title }: Page) {
  const { org } = usePortal();
  const marks = useChoices('attendance', 'status');
  const leaves = useChoices('leave-requests', 'leaveType');
  const [asked, setMonth] = useParam('month');
  const month = asked && dates.parseMonth(asked) ? asked : dates.monthOf(dates.todayKey());
  const state = useApi<AttendanceMonth>(attendancePath(org.slug, month));
  const [marking, setMarking] = useState(false);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Your days at work, on leave and off. HR’s marks and the time tracker’s show here too." />
      <Loaded state={state}>
        {(m) => {
          const now = m.now?.values;
          const byHr = now?.markedFrom === 'hr';
          return (
            <Stack spacing={2}>
              <Card title="Today" action={!byHr && <Button size="small" color="inherit" variant={now ? 'outlined' : 'contained'} onClick={() => setMarking(true)}>{now ? 'Change today' : 'Mark today'}</Button>}>
                <Typography variant="body2">
                  {now ? `${marks.label(now.status)}, marked by ${MARKED_BY[str(now.markedFrom)] ?? 'HR'}.` : 'You have not marked today yet.'}
                  {byHr && ' Ask HR when it is not right.'}
                </Typography>
                <Said>{now?.note}</Said>
              </Card>
              <Card><MonthCalendar month={month} onMonth={setMonth} events={m.month === month ? attendanceEvents(m, marks.label, leaves.label) : []} weeklyOffs={m.weeklyOffs} /></Card>
              {marking && <MarkDialog month={m} onClose={() => setMarking(false)} onDone={() => { setMarking(false); state.reload(); }} />}
            </Stack>
          );
        }}
      </Loaded>
    </Stack>
  );
}
