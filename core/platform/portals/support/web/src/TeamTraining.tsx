/**
 * Team training, for owners and admins: how far each colleague is with the learning videos meant for them, how much
 * they watched in the days asked for, and, one press further, every video of one person.
 */
import { Card, DayBars, formatDate, ScrollBox, SectionHeader, Stat, StatusChip, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import { useState } from 'react';
import { teamPath, type TeamPerson, type TeamReport, type TeamVideo } from './api.ts';
import { Empty, Loading, Problem, SelectField } from './common.tsx';
import { lastDays, PeriodPicker } from './Period.tsx';

const seen = (at: string | null) => (at ? formatDate(at) : 'Never');
const days = (n: number) => (n === 1 ? '1 day' : `${n} days`);

export function TeamTraining({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [period, setPeriod] = useState(() => lastDays(30));
  const [area, setArea] = useState('');
  const [email, setEmail] = useState('');
  const asked = { ...period, area };
  const team = useApi<TeamReport>(teamPath(org.slug, asked));
  const one = useApi<TeamPerson>(email ? teamPath(org.slug, asked, email) : null);
  const shown = email ? one : team;
  const body = () => {
    if (shown.error) return <Problem error={shown.error} retry={shown.reload} />;
    if (email) return one.data ? <Person data={one.data} /> : <Loading />;
    return team.data ? <Team data={team.data} onOpen={setEmail} /> : <Loading />;
  };
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="How far your team is with the learning videos." />
      <PeriodPicker value={period} onChange={setPeriod}>
        <SelectField label="Area" value={area} onChange={setArea} options={team.data?.areas ?? []} all="All areas" />
      </PeriodPicker>
      {email && <Box><Button onClick={() => setEmail('')}>Back to the team</Button></Box>}
      {body()}
    </Stack>
  );
}

function Team({ data, onOpen }: Readonly<{ data: TeamReport; onOpen: (email: string) => void }>) {
  const { people } = data;
  const active = people.filter((p) => p.activeDays > 0).length;
  const ready = people.filter((p) => p.videos > 0 && p.done === p.videos).length;
  return (
    <>
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
        <Stat label="Published videos" value={data.videos} />
        <Stat label="Watched something" value={`${active} of ${people.length}`} hint="People, in these days" />
        <Stat label="Finished everything" value={`${ready} of ${people.length}`} hint="People, of the videos meant for them" />
        <Stat label="Minutes watched" value={people.reduce((sum, p) => sum + p.minutes, 0)} hint="By everyone, in these days" />
      </Box>
      <Card title="People">
        <ScrollBox label="People">
          <Table size="small" aria-label="People">
            <TableHead>
              <TableRow>
                <TableCell>Name</TableCell>
                <TableCell>Finished</TableCell>
                <TableCell align="right">Minutes</TableCell>
                <TableCell align="right">Active days</TableCell>
                <TableCell align="right">Days in a row</TableCell>
                <TableCell>Last watched</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {people.map((p) => (
                <TableRow key={p.email}>
                  <TableCell><Button size="small" onClick={() => onOpen(p.email)}>{p.name}</Button></TableCell>
                  <TableCell>
                    {`${p.done} of ${p.videos}`}
                    <LinearProgress variant="determinate" value={p.percent} aria-label={`${p.name}: ${p.percent}% finished`} />
                  </TableCell>
                  <TableCell align="right">{p.minutes}</TableCell>
                  <TableCell align="right">{p.activeDays}</TableCell>
                  <TableCell align="right">{p.streak}</TableCell>
                  <TableCell>{seen(p.lastAt)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      </Card>
    </>
  );
}

function VideoState({ video }: Readonly<{ video: TeamVideo }>) {
  if (video.skipped) return <StatusChip label="Finished, mostly skipped" tone="warn" />;
  if (video.done) return <StatusChip label="Finished" tone="good" />;
  return video.lastAt ? <StatusChip label={`${video.percent}% watched`} tone="info" /> : <StatusChip label="Not started" />;
}

function Person({ data }: Readonly<{ data: TeamPerson }>) {
  const { person: p, videos } = data;
  return (
    <>
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
        <Stat label="Finished" value={`${p.done} of ${p.videos}`} hint={p.name} />
        <Stat label="Minutes watched" value={p.minutes} hint="In these days" />
        <Stat label="Active days" value={p.activeDays} hint="In these days" />
        <Stat label="In a row" value={days(p.streak)} hint={`Last watched: ${seen(p.lastAt)}`} />
      </Box>
      <Card title="Minutes by day">
        <DayBars
          label={`Minutes per day from ${data.from} to ${data.to}`} height={120}
          bars={data.daily.map((d) => ({ key: d.date, text: `${d.date}: ${d.minutes} minutes`, parts: [{ value: d.minutes, color: 'primary.main' }] }))}
        />
      </Card>
      <Card title="Videos">
        {videos.length === 0 ? <Empty>No videos are meant for this person.</Empty> : (
          <ScrollBox label="Videos">
            <Table size="small" aria-label="Videos">
              <TableHead>
                <TableRow><TableCell>Video</TableCell><TableCell>State</TableCell><TableCell align="right">Really played</TableCell><TableCell>Last watched</TableCell></TableRow>
              </TableHead>
              <TableBody>
                {videos.map((v) => (
                  <TableRow key={v.id}>
                    <TableCell>{v.title}</TableCell>
                    <TableCell><VideoState video={v} /></TableCell>
                    <TableCell align="right">{v.played === null ? 'Not known' : `${v.played}%`}</TableCell>
                    <TableCell>{seen(v.lastAt)}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
    </>
  );
}
