/** Time away from the computer: I claim it, the person who manages my time says yes or no. */
import {
  Card, dates, Empty, errorMessage, formatDate, FormDate, FormDialog, FormNumber, FormSelect, FormText, FormTime, Loading, msg, notifyError, notifySuccess, rules, ScrollBox, t,
  useApi, useConfirm, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, makeClaim, withdrawClaim, type Choices, type Claim, type Me, type MyClaims } from './api.ts';
import { claimWork, ClaimStatus, Frame, hours, isTracked, Loaded, MINUTE, useFresh } from './common.tsx';
import { NoAccess } from './NoAccess.tsx';

/** The most minutes of a day anybody can claim (the server's rule). */
const DAY_MINUTES = 16 * 60;
const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

export const claimSchema = (maxDaysBack: number, today = dates.todayKey()) => y.object({
  day: rules.day().required()
    .test('future', msg('This day is still to come'), (day) => day <= dates.addDays(today, 1))
    .test('old', () => t('Claim time of the last {{days}} days', { days: maxDaysBack }), (day) => day >= dates.addDays(today, -maxDaysBack - 1)),
  from: y.string().trim().matches(TIME, { message: msg('Enter a time like 14:30'), excludeEmptyString: true }).default(''),
  minutes: rules.whole(1, DAY_MINUTES),
  reason: y.string().required(msg('Choose a reason')),
  project: y.string().default(''), task: y.string().default(''),
  note: rules.text(500).required(msg('Say what you did')).min(3),
});

function ClaimDialog({ mine, onClose, onDone }: Readonly<{ mine: MyClaims; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const projects = useApi<Choices>(api(org.slug, 'me/projects'));
  // Made once: sending the same claim again after a lost answer does not claim it twice.
  const [id] = useState(() => crypto.randomUUID());
  const tasksOf = (project: string) => projects.data?.projects.find((p) => p.id === project)?.tasks ?? [];
  const form = useSchemaForm(claimSchema(mine.maxDaysBack), {
    defaultValues: { day: dates.todayKey(), from: '', minutes: '', reason: '', project: '', task: '', note: '' },
    onSubmit: async ({ project, task, ...claim }) => {
      const known = tasksOf(project).some((x) => x.id === task);
      await makeClaim(org.slug, { id, ...claim, project: project || null, task: known ? task : null });
      notifySuccess(t('Your claim was sent.'));
      onDone();
    },
  });
  const tasks = tasksOf(form.watch('project'));
  const fallback = projects.data?.projects.find((p) => p.id === projects.data?.defaultProject)?.name;
  return (
    <FormDialog title={t('New claim')} description={t('It counts as soon as it was approved.')} submitLabel={t('Send')} busyLabel={t('Sending…')} form={form} onClose={onClose}>
      <FormDate name="day" label={t('Day')} required />
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { sm: '1fr 1fr' } }}>
        <FormTime name="from" label={t('From')} hint={t('Optional')} />
        <FormNumber name="minutes" label={t('Minutes')} required />
      </Box>
      <FormSelect name="reason" label={t('Reason')} options={mine.reasons} required />
      {projects.data && projects.data.projects.length > 0 && (
        <FormSelect name="project" label={t('Project')} none={t('No project')} hint={fallback && t('Without one it counts for {{project}}.', { project: fallback })} options={projects.data.projects.map((p) => ({ value: p.id, label: p.client ? `${p.name} (${p.client})` : p.name }))} />
      )}
      {tasks.length > 0 && <FormSelect name="task" label={t('Task')} none={t('No task')} options={tasks.map((x) => ({ value: x.id, label: x.mine ? t('{{title}} (yours)', { title: x.title }) : x.title }))} />}
      <FormText name="note" label={t('What did you do?')} multiline minRows={2} required />
    </FormDialog>
  );
}

function ClaimTable({ mine, onWithdraw }: Readonly<{ mine: MyClaims; onWithdraw: (claim: Claim) => void }>) {
  const reason = (value: string) => mine.reasons.find((r) => r.value === value)?.label ?? value;
  if (mine.claims.length === 0) return <Empty>{t('You have not claimed any time yet.')}</Empty>;
  return (
    <ScrollBox label={t('My claims')}>
      <Table size="small" aria-label={t('My claims')}>
        <TableHead><TableRow>
          <TableCell>{t('Day')}</TableCell><TableCell align="right">{t('Time')}</TableCell><TableCell>{t('What')}</TableCell><TableCell>{t('Status')}</TableCell><TableCell />
        </TableRow></TableHead>
        <TableBody>
          {mine.claims.map((c) => (
            <TableRow key={c.id}>
              <TableCell sx={{ whiteSpace: 'nowrap' }}>{formatDate(c.day)}{c.from && <Typography variant="caption" component="div" color="text.secondary">{t('from {{time}}', { time: c.from })}</Typography>}</TableCell>
              <TableCell align="right" sx={{ whiteSpace: 'nowrap' }}>{hours(c.minutes * MINUTE)}</TableCell>
              <TableCell sx={{ minWidth: 200, overflowWrap: 'anywhere' }}>{reason(c.reason)}<Typography variant="caption" component="div" color="text.secondary">{[claimWork(c), c.note].filter(Boolean).join(' · ')}</Typography></TableCell>
              <TableCell sx={{ minWidth: 140 }}><ClaimStatus value={c.status} />{c.decisionNote && <Typography variant="caption" component="div">{c.decisionNote}</Typography>}</TableCell>
              <TableCell align="right">{c.status === 'pending' && mine.access && <Button color="inherit" size="small" onClick={() => onWithdraw(c)}>{t('Withdraw')}</Button>}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

function MyClaimsPage({ me, making, onMade }: Readonly<{ me: Me; making: boolean; onMade: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const state = useApi<MyClaims>(api(org.slug, 'me/claims'));
  useFresh(['tracker'], state.reload);
  const withdraw = async (claim: Claim) => {
    if (!await confirm({ title: t('Withdraw this claim?'), message: t('Nobody decides on it any more. You can send a new one.'), confirmLabel: t('Withdraw') })) return;
    try {
      await withdrawClaim(org.slug, claim.id);
      state.reload();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  if (!isTracked(me) && state.loading) return <Loading />;
  if (!isTracked(me) && state.data?.claims.length === 0) return <NoAccess me={me} />;
  return (
    <Loaded state={state}>{(mine) => (
      <>
        {!mine.enabled && <Alert severity="info">{t('Your organization does not take claims for off-computer time.')}</Alert>}
        <Card><ClaimTable mine={mine} onWithdraw={(c) => void withdraw(c)} /></Card>
        {making && <ClaimDialog mine={mine} onClose={onMade} onDone={() => { onMade(); state.reload(); }} />}
      </>
    )}</Loaded>
  );
}

export function OffComputer({ title }: Readonly<{ title: string }>) {
  const [making, setMaking] = useState(false);
  return (
    <Frame
      title={title} description={t('Meetings, visits and calls the app could not see. Claim the time here; it counts once it was approved.')}
      actions={(me) => me.access?.active && me.offComputer && <Button variant="contained" color="inherit" onClick={() => setMaking(true)}>{t('New claim')}</Button>}
    >
      {(me) => <MyClaimsPage me={me} making={making} onMade={() => setMaking(false)} />}
    </Frame>
  );
}
