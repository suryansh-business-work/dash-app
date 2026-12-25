/** What guests say: stars and reviews by month, the feeling and themes of what they wrote, and how the places compare. */
import { act, Card, Empty, Loaded, Picker, Rows, send, Side, Stat, TrendChart, useApi, useChoices, useDesk, useOptions } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import type { Feeling, ReviewFigures as Figures } from './api.ts';

const MONTHS = ['3', '6', '12', '24'].map((value) => ({ value, label: `${value} months` }));
const FEELINGS: Feeling[] = ['positive', 'mixed', 'negative'];
const stars = (average: number | null) => (average === null ? '—' : average.toFixed(1));

function Shown({ f, theme }: Readonly<{ f: Figures; theme: (value: string) => string }>) {
  const feeling = useChoices('reviews', 'sentiment').label;
  if (f.reviews === 0) return <Empty>No review in this time.</Empty>;
  const months = f.months.map((m) => m.month);
  return (
    <Stack spacing={2}>
      <Side columns={3}>
        <Stat label="Average stars" value={stars(f.average)} />
        <Stat label="Reviews" value={f.reviews} />
        <Stat label="Answered" value={`${Math.round(f.answered / f.reviews * 100)}%`} />
      </Side>
      <Side>
        <Card><TrendChart title="Reviews by month" type="bar" axis="category" labels={months} series={[{ key: 'reviews', label: 'Reviews', data: f.months.map((m) => m.reviews) }]} /></Card>
        <Card><TrendChart title="Average stars by month" description="A month without reviews shows 0." type="bar" axis="category" labels={months} series={[{ key: 'stars', label: 'Average stars', data: f.months.map((m) => m.average ?? 0) }]} /></Card>
        <Card><TrendChart title="Stars" type="bar" axis="category" labels={f.stars.map((_, n) => `${n + 1} of 5`)} series={[{ key: 'reviews', label: 'Reviews', data: f.stars }]} /></Card>
        <Card><TrendChart title="How guests felt" type="doughnut" axis="category" labels={FEELINGS.map(feeling)} series={[{ key: 'reviews', label: 'Reviews', data: FEELINGS.map((k) => f.feelings[k] ?? 0) }]} /></Card>
      </Side>
      <Card title="What they write about">
        <Rows
          label="What they write about" empty="Nothing in words yet." rows={f.themes} id={(t) => t.theme}
          columns={[{ label: 'About', cell: (t) => theme(t.theme) }, { label: 'Reviews', cell: (t) => t.reviews, end: true }, ...FEELINGS.map((k) => ({ label: feeling(k), cell: (t: Figures['themes'][number]) => t[k], end: true }))]}
        />
      </Card>
    </Stack>
  );
}

export function ReviewFigures({ theme }: Readonly<{ theme: (value: string) => string }>) {
  const { api } = useDesk('reviews');
  const [place, setPlace] = useState('');
  const [months, setMonths] = useState('12');
  const [more, setMore] = useState(0);
  const state = useApi<Figures>(api('reviews/figures', { place, months }));
  const places = useOptions('places');
  const sort = async () => {
    let left = 0;
    const done = await act(async () => { ({ left } = await send<{ left: number }>('POST', api('reviews/sort'))); }, 'Sorted by AI.');
    setMore(left);
    if (done) state.reload();
  };
  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Picker label="Place" value={place} none="Every place" options={places} onChange={setPlace} />
        <Picker label="Time" value={months} options={MONTHS} onChange={setMonths} />
        <Button variant="outlined" color="inherit" onClick={() => void sort()}>{more > 0 ? `Let AI sort ${more} more` : 'Let AI sort them'}</Button>
      </Stack>
      <Loaded state={state}>
        {(f) => (
          <>
            <Shown f={f} theme={theme} />
            <Card title="Places">
              <Rows
                label="Places" empty="No place yet." rows={f.places} id={(p) => p.id}
                columns={[
                  { label: 'Place', cell: (p) => p.name }, { label: 'Reviews', cell: (p) => p.reviews, end: true }, { label: 'Average stars', cell: (p) => stars(p.average), end: true },
                  { label: 'To answer', cell: (p) => p.toAnswer, end: true }, { label: 'Open complaints', cell: (p) => p.complaints, end: true },
                ]}
              />
            </Card>
          </>
        )}
      </Loaded>
    </Stack>
  );
}
