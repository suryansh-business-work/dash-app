import { Alert, Box, Button, Paper, Stack, Typography } from '@mui/material';
import PauseIcon from '@mui/icons-material/Pause';
import PlayIcon from '@mui/icons-material/PlayArrow';
import DotIcon from '@mui/icons-material/FiberManualRecord';
import StopIcon from '@mui/icons-material/Stop';
import type { Settings } from '../../shared/api.ts';
import type { Snapshot } from '../../shared/state.ts';
import { t, tn, type TextKey } from '../../shared/texts.ts';
import { clockTime, timer } from '../../shared/time.ts';
import { useAction, useApp, useCall, type Action } from '../bridge.tsx';
import { numberOf, timeOf } from '../format.ts';
import { Columns, ErrorLine, Facts, Page, Section } from '../kit/layout.tsx';
import { AttendanceCard } from './AttendanceCard.tsx';
import { DayProgress } from './DayProgress.tsx';
import { EarningsCard } from './EarningsCard.tsx';
import { LastShot } from './LastShot.tsx';
import { PresenceForm } from './PresenceForm.tsx';
import { WorkForm } from './WorkForm.tsx';

/** Today: the timer with its big buttons, what is worked on, the day so far and what waits to be sent. */
export function Dashboard({ onDetail }: Readonly<{ onDetail: () => void }>) {
  const { settings, today } = useApp();
  return (
    <Page title={t('today.title')}>
      {settings?.askAttendance && today && <AttendanceCard key={today.day} />}
      <Recorder />
      <Columns>
        {today && <TodaySection onDetail={onDetail} />}
        <Stack spacing={3}>
          <PresenceForm />
          <EarningsCard />
        </Stack>
      </Columns>
      {settings?.schedule.enabled && <ScheduleLine schedule={settings.schedule} />}
    </Page>
  );
}

const ScheduleLine = ({ schedule: { start, stop } }: Readonly<{ schedule: Settings['schedule'] }>) => <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t('schedule.info', { start, stop })}</Typography>;

const STATES = {
  stopped: { color: 'text.secondary', Icon: StopIcon }, recording: { color: 'success.main', Icon: DotIcon }, paused: { color: 'warning.main', Icon: PauseIcon },
} as const;

function Recorder() {
  const { recording, mayRecord } = useApp();
  const action = useAction();
  const { state, pause, idle, activeMs } = recording;
  const { color, Icon } = STATES[state];
  const label: TextKey = idle && state === 'recording' ? 'record.idle' : `record.${state}`;
  return (
    <Paper component="section" variant="outlined" aria-label={t('record.session')} sx={{ p: { xs: 2, sm: 4 } }}>
      <Box sx={{ display: 'grid', gap: { xs: 3, md: 5 }, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'minmax(0, 1fr) minmax(0, 1fr)' } }}>
        <Stack spacing={2}>
          <Stack role="status" direction="row" spacing={1} sx={{ alignItems: 'center', color }}>
            <Icon aria-hidden="true" />
            <Typography sx={{ fontWeight: 600 }}>{t(label)}</Typography>
          </Stack>
          <Box>
            <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t('record.session')}</Typography>
            <Typography component="p" role="timer" sx={{ fontSize: 'clamp(2.75rem, 13vw, 4.5rem)', lineHeight: 1.1, fontWeight: 700, letterSpacing: '-0.03em', fontVariantNumeric: 'tabular-nums', overflowWrap: 'normal' }}>{timer(activeMs)}</Typography>
          </Box>
          {pause && <Typography>{t(`paused.${pause}`)}</Typography>}
          {!mayRecord.ok && <Alert severity="warning"><strong>{t('record.may')}.</strong> {mayRecord.code === 'offline' ? t('paused.offline') : mayRecord.message}</Alert>}
          <ErrorLine text={action.error} />
          <Controls action={action} />
          <Counts recording={recording} />
        </Stack>
        <WorkForm />
      </Box>
    </Paper>
  );
}

function Controls({ action: { busy, run } }: Readonly<{ action: Action }>) {
  const { recording: { state }, mayRecord } = useApp();
  const call = useCall();
  // Starting belongs to the form beside it: it starts with what is chosen there.
  if (state === 'stopped') return <Box><Button type="submit" form="work" variant="contained" size="large" startIcon={<PlayIcon />} disabled={!mayRecord.ok} sx={{ width: { xs: '100%', sm: 240 } }}>{t('record.start')}</Button></Box>;
  const main = state === 'paused'
    ? <Button variant="contained" size="large" startIcon={<PlayIcon />} loading={busy} disabled={!mayRecord.ok} onClick={() => void run(() => call('record.resume'))}>{t('record.resume')}</Button>
    : <Button variant="contained" size="large" startIcon={<PauseIcon />} loading={busy} onClick={() => void run(() => call('record.pause'))}>{t('record.pause')}</Button>;
  return (
    <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1.5, '& > *': { flex: '1 1 130px', maxWidth: 240 } }}>
      {main}
      <Button size="large" startIcon={<StopIcon />} onClick={() => void run(() => call('record.stop'))}>{t('record.stop')}</Button>
    </Stack>
  );
}

function Counts({ recording: { state, keys, clicks, lastShotAt } }: Readonly<{ recording: Snapshot['recording'] }>) {
  const { settings, account } = useApp();
  if (state === 'stopped') return null;
  const shot = lastShotAt === null ? t('record.noShot') : t('record.lastShot', { time: timeOf(lastShotAt, account?.person.timeZone) });
  return (
    <Stack spacing={1.5}>
      <Facts items={[{ label: t('record.keys'), value: numberOf(keys) }, { label: t('record.clicks'), value: numberOf(clicks) }]} />
      <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t('record.counts')} {settings?.screenshots.perInterval ? shot : t('record.shotsOff')}.</Typography>
      {lastShotAt !== null && <LastShot />}
    </Stack>
  );
}

function TodaySection({ onDetail }: Readonly<{ onDetail: () => void }>) {
  const { today: day, waiting, lastSentAt, online, diskFull, account } = useApp();
  const call = useCall();
  const { error, run } = useAction();
  const today = day!;
  const worked = today.activeMs + today.offComputerMs;
  const left = today.targetMs - worked;
  const items = [
    { label: t('today.present'), value: t(today.present ? 'today.present.yes' : 'today.present.no') },
    { label: t('today.idle'), value: clockTime(today.idleMs) }, { label: t('today.away'), value: clockTime(today.offComputerMs) },
    ...(today.targetMs > 0 ? [{ label: t(left >= 0 ? 'today.left' : 'today.over'), value: clockTime(Math.abs(left)) }] : []),
  ];
  const parts = (['intervals', 'screenshots'] as const).filter((kind) => waiting[kind] > 0).map((kind) => tn(`waiting.${kind}`, waiting[kind]));
  const sent = lastSentAt === null ? t('today.sent') : `${t('today.sent')}. ${t('today.sentAt', { time: timeOf(lastSentAt, account?.person.timeZone) })}`;
  return (
    <Section title={t('today.worked')}>
      <Stack spacing={2.5}>
        <DayProgress worked={worked} target={today.targetMs} />
        {today.dayOff && <Typography>{t(`today.off.${today.dayOff.kind}`, { name: today.dayOff.name })}</Typography>}
        <Facts items={items} />
        <Typography variant="body2">{parts.length > 0 ? `${t('today.waiting')}: ${parts.join(', ')}` : sent}</Typography>
        {!online && <Alert severity="info">{t('today.offline')}</Alert>}
        {diskFull && <Alert severity="error">{t('today.diskFull')}</Alert>}
        <ErrorLine text={error} />
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1.5 }}>
          <Button onClick={onDetail}>{t('today.detail')}</Button>
          <Button variant="text" onClick={() => void run(() => call('open', { what: 'myTime' }))}>{t('today.openMyPage')}</Button>
        </Stack>
      </Stack>
    </Section>
  );
}
