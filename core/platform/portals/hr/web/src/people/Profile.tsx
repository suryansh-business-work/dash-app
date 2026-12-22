/** One employee: overview, job, pay, bank, leave, targets and history, with the actions HR takes on the record. */
import { Card, KeyValues, StatusChip, UrlTabs, dates, errorMessage, formatDate, formatDateTime, formatMoney, sectionPath, useApi, useChoices } from '@dashapp/platform-ui';
import ArrowBack from '@mui/icons-material/ArrowBack';
import Alert from '@mui/material/Alert';
import Avatar from '@mui/material/Avatar';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { hrApi, hrDelete, num, parseJson, text, type CompLine, type HistoryDetail, type Profile as ProfileData, type Rec } from '../api.ts';
import { Loaded } from '../common.tsx';
import { RevealNumber } from '../bank/Reveal.tsx';
import { AdjustDialog } from '../leave/AdjustDialog.tsx';
import { BalanceTable } from '../leave/BalanceTable.tsx';
import { HISTORY, LEAVE_STATUS, LEAVE_TONE, JOB_REASON, LINE_KIND, PAY_REASON, STATUS, STATUS_TONE, WEEKDAYS, label } from '../labels.ts';
import { BankDialog, CancelExitDialog, ExitDialog, JobDialog, PayDialog, PersonalDialog, RehireDialog } from './dialogs.tsx';
import { AboutDialog, WorkDialog } from './DetailDialogs.tsx';
import { WORK_FROM, WORK_TIME, type Details } from './details.ts';
import { AccountPanel } from './AccountPanel.tsx';
import { EmailCard } from './EmailCard.tsx';
import { PapersPanel } from './PapersPanel.tsx';
import { PayChoice } from './PayChoice.tsx';
import { WriteDialog } from '../mails/Emails.tsx';
import { useEmployees, useSettings } from './fields.tsx';
import { photoUrl } from './photo.ts';
import { byRate } from './schemas.ts';

type Dialog = 'personal' | 'job' | 'pay' | 'bank' | 'exit' | 'cancel-exit' | 'rehire' | 'adjust' | 'work' | 'about' | 'email' | null;

/** Someone else's name, opening their profile. */
const PersonLink = ({ id, name }: Readonly<{ id: string; name: string }>) => <Link component={RouterLink} to={`?employee=${encodeURIComponent(id)}`}>{name}</Link>;

type Props = Readonly<{ org: string; id: string; canAct: boolean; onBack: () => void }>;

export function Profile({ org, id, canAct, onBack }: Props) {
  const state = useApi<ProfileData>(hrApi(org, `employees/${encodeURIComponent(id)}/profile`));
  return (
    <Stack spacing={2}>
      <Box><Button color="inherit" startIcon={<ArrowBack />} onClick={onBack}>All employees</Button></Box>
      <Loaded state={state}>{(p) => <ProfileBody org={org} profile={p} canAct={canAct} reload={state.reload} />}</Loaded>
    </Stack>
  );
}

function ProfileBody({ org, profile, canAct, reload }: Readonly<{ org: string; profile: ProfileData; canAct: boolean; reload: () => void }>) {
  const e = profile.employee;
  const [dialog, setDialog] = useState<Dialog>(null);
  const settings = useSettings(org, canAct);
  // The pay form starts from the salary template, so it opens once the settings are in (or failed to load).
  const settingsReady = settings.data !== null || settings.error !== null;
  const working = useEmployees(org, dialog === 'job' || dialog === 'exit' || dialog === 'rehire').filter((m) => m.id !== e.id && m.values.status !== 'exited');
  const status = text(e, 'status');
  const close = () => setDialog(null);
  const done = () => { setDialog(null); reload(); };
  const base = { org, employee: e, onClose: close, onDone: done };
  const lists = { managers: working, departments: settings.departments, locations: settings.locations };

  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
        <Avatar src={photoUrl(org, e.id, profile.details.photo)} alt="" aria-hidden sx={{ width: 56, height: 56 }}>{text(e, 'name').slice(0, 1)}</Avatar>
        <Box sx={{ flexGrow: 1 }}>
          <Typography variant="h1">{text(e, 'name')}</Typography>
          <Typography variant="body2" color="text.secondary">
            {[text(e, 'employeeCode'), text(e, 'jobTitle'), text(e, 'department')].filter(Boolean).join(' · ')}
          </Typography>
        </Box>
        <StatusChip label={label(STATUS, status)} tone={STATUS_TONE[status]} />
      </Stack>
      {status === 'on-notice' && <Alert severity="warning">Serving notice until {formatDate(text(e, 'exitDate'))}.</Alert>}
      {canAct && (
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }} aria-label={`Actions for ${text(e, 'name')}`}>
          {status !== 'exited' && <>
            <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('personal')}>Edit personal details</Button>
            <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('job')}>Change job</Button>
            <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('work')}>Work arrangement</Button>
            <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('about')}>Photo and bio</Button>
            <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('pay')}>Revise pay</Button>
            <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('bank')}>Edit bank details</Button>
            <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('adjust')}>Adjust leave</Button>
          </>}
          <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('email')}>Send an email</Button>
          {(status === 'active' || status === 'onboarding') && <Button size="small" variant="outlined" color="error" onClick={() => setDialog('exit')}>Record exit</Button>}
          {status === 'on-notice' && <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('cancel-exit')}>Cancel exit</Button>}
          {status === 'exited' && <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('rehire')}>Rehire</Button>}
        </Stack>
      )}
      <UrlTabs label={`About ${text(e, 'name')}`} items={[
        { value: 'overview', label: 'Overview', content: <OverviewTab org={org} profile={profile} canAct={canAct} reload={reload} /> },
        { value: 'job', label: 'Job', content: <JobTab profile={profile} /> },
        { value: 'pay', label: 'Pay', content: <PayTab org={org} profile={profile} canAct={canAct} reload={reload} /> },
        { value: 'bank', label: 'Bank & IDs', content: <BankTab employee={e} /> },
        { value: 'leave', label: 'Leave', content: <LeaveTab profile={profile} /> },
        { value: 'targets', label: 'Targets', content: <TargetsTab targets={profile.targets} /> },
        ...(canAct ? [
          { value: 'papers', label: 'To sign', content: <PapersPanel org={org} employee={e} /> },
          { value: 'account', label: 'Account', content: <AccountPanel org={org} employee={e} onChanged={reload} /> },
        ] : []),
        { value: 'history', label: 'History', content: <HistoryTab history={profile.history} /> },
      ]} />

      {dialog === 'personal' && <PersonalDialog {...base} />}
      {dialog === 'email' && <WriteDialog org={org} employee={e} onClose={close} onDone={close} />}
      {dialog === 'work' && <WorkDialog {...base} details={profile.details} />}
      {dialog === 'about' && <AboutDialog {...base} details={profile.details} />}
      {dialog === 'job' && <JobDialog {...base} {...lists} />}
      {dialog === 'pay' && settingsReady && <PayDialog {...base} template={settings.template} revisions={profile.compensation} />}
      {dialog === 'bank' && <BankDialog {...base} />}
      {dialog === 'exit' && <ExitDialog {...base} managers={working} reports={profile.reports.length} />}
      {dialog === 'cancel-exit' && <CancelExitDialog {...base} />}
      {dialog === 'rehire' && <RehireDialog {...base} {...lists} />}
      {dialog === 'adjust' && <AdjustDialog org={org} year={profile.balances?.year ?? Number(dates.todayKey().slice(0, 4))} employee={{ id: e.id, name: text(e, 'name') }} onClose={close} onDone={done} />}
    </Stack>
  );
}

function OverviewTab({ org, profile, canAct, reload }: Readonly<{ org: string; profile: ProfileData; canAct: boolean; reload: () => void }>) {
  const exits = useChoices('employees', 'exitType');
  const genders = useChoices('employees', 'gender');
  const { employee: e, details } = profile;
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 1.5 }}>
      <Card title="Personal details">
        <KeyValues items={[
          ['Work email', text(e, 'email')], ['Personal email', text(e, 'personalEmail')], ['Phone', text(e, 'phone')],
          ['Date of birth', text(e, 'dateOfBirth') && formatDate(text(e, 'dateOfBirth'))], ['Gender', genders.label(e.values.gender)],
          ['Address', text(e, 'address')], ['Permanent address', text(e, 'permanentAddress')], ['Emergency contact', text(e, 'emergencyContact')],
        ]} />
      </Card>
      {canAct && profile.emails && <EmailCard org={org} id={e.id} emails={profile.emails} onChanged={reload} />}
      <Card title="Direct reports">
        {profile.reports.length === 0 ? <Typography variant="body2" color="text.secondary">No one reports to this person.</Typography> : (
          <List dense disablePadding>{profile.reports.map((r) => <ListItem key={r.id} disableGutters><ListItemText primary={<PersonLink id={r.id} name={r.name} />} secondary={r.jobTitle ?? undefined} /></ListItem>)}</List>
        )}
      </Card>
      {profile.seats.length > 0 && (
        <Card title="On the org chart">
          <List dense disablePadding>
            {profile.seats.map((seat) => (
              <ListItem key={seat.id} disableGutters>
                <ListItemText primary={<Link variant="body2" component={RouterLink} to={`${sectionPath(org, 'org-chart')}?structure=${encodeURIComponent(seat.structure.id)}&seat=${encodeURIComponent(seat.id)}`}>{seat.title}</Link>}
                  secondary={seat.structure.name} />
              </ListItem>
            ))}
          </List>
        </Card>
      )}
      {(details.bio || details.links.length > 0) && (
        <Card title="About">
          <Stack spacing={1}>
            {details.bio && <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{details.bio}</Typography>}
            {details.links.map((l) => <Link key={l.url} variant="body2" href={l.url} target="_blank" rel="noopener noreferrer">{l.label}</Link>)}
          </Stack>
        </Card>
      )}
      {text(e, 'exitDate') && (
        <Card title="Exit">
          <KeyValues items={[
            ['Exit type', exits.label(e.values.exitType)], ['Resignation date', text(e, 'resignationDate') && formatDate(text(e, 'resignationDate'))],
            ['Last working day', formatDate(text(e, 'exitDate'))], ['Reason', text(e, 'exitReason')],
            ['Eligible for rehire', e.values.eligibleForRehire === true ? 'Yes' : e.values.eligibleForRehire === false ? 'No' : ''],
          ]} />
        </Card>
      )}
    </Box>
  );
}

function JobTab({ profile }: Readonly<{ profile: ProfileData }>) {
  const employment = useChoices('employees', 'employmentType');
  const e = profile.employee;
  return (
    <Stack spacing={1.5}>
      <Card title="Job">
      <KeyValues items={[
        ['Job title', text(e, 'jobTitle')], ['Department', text(e, 'department')], ['Work location', text(e, 'location')],
        ['Reports to', profile.manager ? <PersonLink id={profile.manager.id} name={profile.manager.name} /> : ''], ['Employment type', employment.label(e.values.employmentType)],
        ['Date of joining', text(e, 'joinDate') && formatDate(text(e, 'joinDate'))], ['Probation ends', text(e, 'probationEndDate') && formatDate(text(e, 'probationEndDate'))],
        ['Notice period (days)', num(e, 'noticePeriodDays') ?? ''],
      ]} />
    </Card>
    <WorkCard details={profile.details} />
    </Stack>
  );
}

function WorkCard({ details: d }: Readonly<{ details: Details }>) {
  const countries = useChoices('holidays', 'countries');
  return (
    <Card title="Work arrangement">
      <KeyValues items={[
        ['Position', d.names.position], ['Team', d.names.team], ['Grade', d.names.grade], ['Shift', d.names.shift],
        ['Working time', label(WORK_TIME, d.workTime)], ['Works from', [label(WORK_FROM, d.workFrom), d.workNote].filter(Boolean).join(' · ')],
        ['Hours a day', d.hoursPerDay ?? 'As the company'], ['Work days', WEEKDAYS.filter(([day]) => d.workDays.includes(day)).map(([, name]) => name).join(', ') || 'As the company'],
        ['Place', [d.city, d.region, countries.label(d.country)].filter(Boolean).join(', ') || 'As the company'],
      ]} />
    </Card>
  );
}

/** "₹500.00 for an hour" of a pay revision by rate. */
const rateOf = (rec: Rec) => `${formatMoney(num(rec, 'rate'), text(rec, 'currency') || undefined)} for ${rec.values.basis === 'day' ? 'a day' : 'an hour'}`;

function PayTab({ org, profile, canAct, reload }: Readonly<{ org: string; profile: ProfileData; canAct: boolean; reload: () => void }>) {
  const today = dates.todayKey();
  const [problem, setProblem] = useState<string | null>(null);
  const withdraw = async (rec: Rec) => {
    if (!window.confirm(`Withdraw the revision starting ${formatDate(text(rec, 'effectiveFrom'))}? It has not taken effect yet.`)) return;
    try {
      await hrDelete(org, `compensation/${encodeURIComponent(rec.id)}`);
      reload();
    } catch (err) {
      setProblem(errorMessage(err));
    }
  };
  const c = profile.current;
  const now = profile.compensation.find((r) => text(r, 'effectiveFrom') <= today);
  return (
    <Stack spacing={1.5}>
      <Card title="In force">
        {now && byRate(now.values.basis) ? <KeyValues items={[['Pay type', text(now, 'payType')], ['Rate', rateOf(now)]]} /> : c ? (
          <KeyValues columns={4} items={[
            ['Gross / month', formatMoney(c.gross)], ['Target-linked', formatMoney(c.variable)], ['Deductions', formatMoney(c.deductions)],
            ['Net / month', formatMoney(c.net)], ['Employer cost', formatMoney(c.employer)], ['Annual CTC', formatMoney(c.annualCtc)],
          ]} />
        ) : <Typography variant="body2" color="text.secondary">No pay recorded yet.</Typography>}
      </Card>
      {problem && <Alert severity="error">{problem}</Alert>}
      {canAct && <PayChoice org={org} id={profile.employee.id} />}
      <Card title="Pay history">
        {profile.compensation.length === 0 ? <Typography variant="body2" color="text.secondary">No pay recorded yet.</Typography> : (
          <Stack spacing={1.5}>
            {profile.compensation.map((rec) => {
              const lines = parseJson<CompLine[]>(rec.values.lines, []);
              const upcoming = text(rec, 'effectiveFrom') > today;
              return (
                <Box key={rec.id}>
                  <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
                    <Typography variant="body2" sx={{ fontWeight: 600, flexGrow: 1 }}>
                      From {formatDate(text(rec, 'effectiveFrom'))} · {label(PAY_REASON, rec.values.reason)}{text(rec, 'payType') && ` · ${text(rec, 'payType')}`}
                    </Typography>
                    {upcoming && <StatusChip label="Upcoming" tone="info" />}
                    {upcoming && canAct && <Button size="small" color="error" onClick={() => void withdraw(rec)}>Withdraw</Button>}
                  </Stack>
                  {byRate(rec.values.basis) && <Typography variant="body2" color="text.secondary">{rateOf(rec)}</Typography>}
                  {lines.map((l, i) => (
                    <Typography key={i} variant="body2" color="text.secondary">
                      {l.label} · {label(LINE_KIND, l.kind)} · {formatMoney(l.amount)}{l.targetLinked ? ' · Target-linked' : ''}
                    </Typography>
                  ))}
                </Box>
              );
            })}
          </Stack>
        )}
      </Card>
      {profile.lines.length > 0 && (
        <Card title="Salaries paid">
          <List dense disablePadding>
            {profile.lines.map((l) => (
              <ListItem key={l.id} disableGutters>
                <ListItemText primary={dates.formatMonth(text(l, 'month'))} secondary={`Net ${formatMoney(num(l, 'net'))}${l.values.held === true ? ' · On hold' : ''}`} />
              </ListItem>
            ))}
          </List>
        </Card>
      )}
    </Stack>
  );
}

function BankTab({ employee: e }: Readonly<{ employee: Rec }>) {
  if (!text(e, 'bankAccountMasked')) return <Typography variant="body2" color="text.secondary">No bank details recorded.</Typography>;
  return (
    <Card title="Bank & IDs">
      <KeyValues items={[
        ['Account holder name', text(e, 'bankAccountName')], ['Account number', <RevealNumber masked={text(e, 'bankAccountMasked')} path={`employees/${encodeURIComponent(e.id)}/bank/reveal`} />],
        ['Bank code', text(e, 'ifsc')], ['Bank name', text(e, 'bankName')], ['Tax ID', text(e, 'pan')], ['Social security number', text(e, 'uan')],
      ]} />
    </Card>
  );
}

function LeaveTab({ profile }: Readonly<{ profile: ProfileData }>) {
  const kinds = useChoices('leave', 'leaveType');
  return (
    <Stack spacing={1.5}>
      <Card title={profile.balances ? `Leave balances ${formatDate(profile.balances.from)} to ${formatDate(profile.balances.to)}` : 'Leave balances'}>
        <BalanceTable balances={profile.balances?.balances ?? []} />
      </Card>
      <Card title="Adjustments by HR">
        {profile.adjustments.length === 0 ? <Typography variant="body2" color="text.secondary">No adjustments this year.</Typography> : (
          <List dense disablePadding>
            {profile.adjustments.map((a) => {
              const d = num(a, 'days') ?? 0;
              return (
                <ListItem key={a.id} disableGutters>
                  <ListItemText primary={`${Math.abs(d)} ${Math.abs(d) === 1 ? 'day' : 'days'} of ${kinds.label(a.values.leaveType)} ${d > 0 ? 'added' : 'taken away'}`}
                    secondary={`${text(a, 'note')} (${a.createdBy}, ${formatDateTime(a.createdAt)})`} />
                </ListItem>
              );
            })}
          </List>
        )}
      </Card>
      <Card title="Leave requests">
        {profile.leave.length === 0 ? <Typography variant="body2" color="text.secondary">No leave has been asked for yet.</Typography> : (
          <List dense disablePadding>
            {profile.leave.map((l) => (
              <ListItem key={l.id} disableGutters secondaryAction={<StatusChip label={label(LEAVE_STATUS, l.values.status)} tone={LEAVE_TONE[text(l, 'status')]} />}>
                <ListItemText primary={`${kinds.label(l.values.leaveType)} · ${num(l, 'days') ?? ''} days`} secondary={`${formatDate(text(l, 'startDate'))} to ${formatDate(text(l, 'endDate'))}`} />
              </ListItem>
            ))}
          </List>
        )}
      </Card>
    </Stack>
  );
}

function TargetsTab({ targets }: Readonly<{ targets: Rec[] }>) {
  if (targets.length === 0) return <Typography variant="body2" color="text.secondary">No monthly targets yet.</Typography>;
  return (
    <Card title="Monthly targets">
      <List dense disablePadding>
        {targets.map((t) => (
          <ListItem key={t.id} disableGutters secondaryAction={<Chip size="small" label={text(t, 'status')} />}>
            <ListItemText primary={`${text(t, 'title')} · ${dates.formatMonth(text(t, 'month'))}`}
              secondary={num(t, 'completionPercent') !== null ? `Reviewed at ${num(t, 'completionPercent')}%` : text(t, 'selfComment') || undefined} />
          </ListItem>
        ))}
      </List>
    </Card>
  );
}

/** Job and pay changes keep the reason they chose from a list; others keep it in words. */
const REASON = { ...PAY_REASON, ...JOB_REASON };

const show = (v: unknown) => (v === null || v === undefined || v === '' ? 'Not set' : typeof v === 'object' ? JSON.stringify(v) : String(v));

function HistoryTab({ history }: Readonly<{ history: Rec[] }>) {
  if (history.length === 0) return <Typography variant="body2" color="text.secondary">No history yet.</Typography>;
  return (
    <List disablePadding aria-label="History">
      {history.map((h) => {
        const details = parseJson<HistoryDetail[]>(h.values.details, []);
        return (
          <ListItem key={h.id} disableGutters alignItems="flex-start">
            <ListItemText
              primary={`${label(HISTORY, h.values.kind)}${text(h, 'summary') && text(h, 'summary') !== label(HISTORY, h.values.kind) ? ` — ${text(h, 'summary')}` : ''}`}
              secondary={
                <>
                  {h.createdBy} · {formatDateTime(h.createdAt)}{text(h, 'effectiveDate') ? ` · Effective ${formatDate(text(h, 'effectiveDate'))}` : ''}
                  {text(h, 'reason') && <><br />{label(REASON, h.values.reason)}</>}
                  {text(h, 'note') && <><br />{text(h, 'note')}</>}
                  {details.map((d) => <span key={d.field}><br />{d.label}: {show(d.from)} → {show(d.to)}</span>)}
                </>
              }
            />
          </ListItem>
        );
      })}
    </List>
  );
}
