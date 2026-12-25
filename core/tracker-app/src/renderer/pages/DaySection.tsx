import { Box, Stack, Typography } from '@mui/material';
import { useCallback, type ReactNode } from 'react';
import type { DayDetail, Mark } from '../../shared/api.ts';
import { t } from '../../shared/texts.ts';
import { clockTime } from '../../shared/time.ts';
import { useApp, useCall, useLoad } from '../bridge.tsx';
import { longDay, numberOf, timeOf } from '../format.ts';
import { Columns, Empty, Loading, Section } from '../kit/layout.tsx';
import { DayPlaces } from './DayPlaces.tsx';
import { Shots } from './Shots.tsx';

const list = { m: 0, p: 0, listStyle: 'none', display: 'grid', gap: 1.5 } as const;

/** One day: the attendance, sessions, apps, screenshots and places. */
export function DaySection({ day }: Readonly<{ day: string }>) {
  const call = useCall();
  const detail = useLoad(useCallback(() => call('time.day', { day }), [call, day]));
  return (
    <Section title={longDay(day)}>
      <Loading from={detail}>
        {({ sessions, apps, screenshots, attendance }) => (
          <Stack spacing={4}>
            {attendance && <AttendanceLine mark={attendance} />}
            <Columns min={280}>
              <Part title={t('time.sessions')}>{sessions.length > 0 ? <Sessions sessions={sessions} /> : <Empty text={t('time.noSessions')} />}</Part>
              {apps.length > 0 && <Part title={t('time.apps')}><Apps apps={apps} /></Part>}
            </Columns>
            <Part title={t('time.screenshots')}>{screenshots.length > 0 ? <Shots shots={screenshots} onDeleted={detail.reload} /> : <Empty text={t('time.noShots')} />}</Part>
            <Part title={t('time.places')}><DayPlaces day={day} /></Part>
          </Stack>
        )}
      </Loading>
    </Section>
  );
}

const Part = ({ title, children }: Readonly<{ title: string; children: ReactNode }>) => (
  <Box sx={{ minWidth: 0 }}>
    <Typography variant="h3" sx={{ mb: 1.5 }}>{title}</Typography>
    {children}
  </Box>
);

function AttendanceLine({ mark: { at, label, note } }: Readonly<{ mark: Mark }>) {
  const zone = useApp().account!.person.timeZone;
  return <Typography>{[t('time.attendance', { time: timeOf(at, zone), status: label }), note].filter(Boolean).join('. ')}</Typography>;
}

function Sessions({ sessions }: Readonly<{ sessions: DayDetail['sessions'] }>) {
  const zone = useApp().account!.person.timeZone;
  return (
    <Box component="ul" sx={list}>
      {sessions.map(({ id, startedAt, endedAt, project, task, note, activeMs, keys, clicks }) => (
        <Box component="li" key={id} sx={{ borderLeft: 2, borderColor: 'divider', pl: 1.5 }}>
          <Typography sx={{ fontWeight: 600 }}>{t('time.sessionRange', { from: timeOf(startedAt, zone), to: endedAt === null ? t('time.running') : timeOf(endedAt, zone) })} · {clockTime(activeMs)}</Typography>
          <Typography variant="body2">{[project ?? t('record.noProject'), task, note].filter(Boolean).join(' · ')}</Typography>
          <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t('time.sessionCounts', { keys: numberOf(keys), clicks: numberOf(clicks) })}</Typography>
        </Box>
      ))}
    </Box>
  );
}

const Apps = ({ apps }: Readonly<{ apps: DayDetail['apps'] }>) => (
  <Box component="ul" sx={list}>
    {apps.map(({ name, ms }) => (
      <Stack component="li" key={name} direction="row" spacing={2} sx={{ justifyContent: 'space-between' }}>
        <Typography variant="body2">{name}</Typography>
        <Typography variant="body2" sx={{ fontWeight: 600, fontVariantNumeric: 'tabular-nums' }}>{clockTime(ms)}</Typography>
      </Stack>
    ))}
  </Box>
);
