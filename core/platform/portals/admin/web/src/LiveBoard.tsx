/**
 * Who is using the portals right now, in counts only (README, "Live board"). The server keeps it fresh. A city or an
 * earlier day shows the same figures for that alone; without one it is the board itself, with its TV view and links.
 */
import { BoardPage, ChartGrid, SectionHeader, Stat, useApi, usePolling, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ComponentProps } from 'react';
import { liveFiguresPath, memberStatsPath, type MemberStats } from './api.ts';
import { Loading, Problem, text, useManager } from './common.tsx';

const ABOUT = 'How many people are on now, in which portals, and how that changes. It shows numbers only, never who.';
const TILES = { display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(min(200px, 100%), 1fr))', gap: 2 };
const DAY = 86_400_000;

/** `2026-12-19`, as the clock of this browser has it. */
export const dayOf = (at: Date) => [at.getFullYear(), at.getMonth() + 1, at.getDate()].map((n) => String(n).padStart(2, '0')).join('-');

export function LiveBoard({ title }: Readonly<{ title: string }>) {
  if (useManager()) return <Looking title={title} />;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={ABOUT} />
      <Alert severity="info">Only organization owners and admins can open this dashboard.</Alert>
    </Stack>
  );
}

function Looking({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [city, setCity] = useState('');
  const [date, setDate] = useState('');
  const cities = useApi<MemberStats>(memberStatsPath(org.slug, 7)).data?.cities ?? [];
  const now = new Date();
  const some = city !== '' || date !== '';
  return (
    <Stack spacing={2}>
      <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
        <TextField select label="City" value={city} onChange={text(setCity)} size="small" sx={{ minWidth: 180 }}>
          <MenuItem value="">All cities</MenuItem>
          {cities.map((c) => <MenuItem key={c.label} value={c.label}>{c.label}</MenuItem>)}
        </TextField>
        <TextField
          type="date"
          label="Day"
          value={date}
          onChange={text(setDate)}
          size="small"
          slotProps={{ inputLabel: { shrink: true }, htmlInput: { min: dayOf(new Date(now.getTime() - 399 * DAY)), max: dayOf(now) } }}
        />
        {some && <Button color="inherit" sx={{ minHeight: 44 }} onClick={() => { setCity(''); setDate(''); }}>Show everyone, now</Button>}
      </Stack>
      {some ? <Figures key={`${city}|${date}`} title={title} city={city} date={date} /> : <BoardPage id="live" title={title} description={ABOUT} />}
    </Stack>
  );
}

type Live = Readonly<{ kpis: Array<{ id: string; label: string; value: number; hint: string }>; charts: ComponentProps<typeof ChartGrid>['charts'] }>;

/** The figures of one city, one day, or both. Those of now are read again every 15 seconds. */
function Figures({ title, city, date }: Readonly<{ title: string; city: string; date: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Live>(liveFiguresPath(org.slug, { city, date }));
  const past = date !== '' && date !== dayOf(new Date());
  usePolling(reload, { intervalMs: 15_000, enabled: !past });
  const hours = data?.charts.some((c) => c.id === 'hours');
  return (
    <>
      <SectionHeader title={title} description={ABOUT} />
      {error ? <Problem error={error} retry={reload} /> : data ? (
        <>
          {city && <Typography variant="body2" color="text.secondary">{`Only people whose profile says ${city}.`}</Typography>}
          {!hours && <Alert severity="info">Hours and portals are kept for today and yesterday. Older days show how many people were here.</Alert>}
          <Box sx={TILES}>{data.kpis.map((k) => <Stat key={k.id} label={k.label} value={k.value} hint={k.hint} />)}</Box>
          <ChartGrid charts={data.charts} />
        </>
      ) : <Loading />}
    </>
  );
}
