/** Repeating events: the list, and one rule with its dates to come, changing all of them and ending it. */
import { Card, DetailHero, DetailPage, ModuleDataTable, notifySuccess, StatTile, StatusChip, useApi, useConfirm, usePortal } from '@dashapp/platform-ui';
import Add from '@mui/icons-material/Add';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import { useState } from 'react';
import type { SeriesPage } from '../api.ts';
import { act, Choice, dayText, Line, Lines, Page, send, useDesk, when } from '../common.tsx';
import { EventForm } from './EventForm.tsx';

/** "Every 2 weeks on Monday, Friday until 31 December 2027" */
export function ruleText({ every, interval, weekdays, until }: SeriesPage['rule'], label: (day: string) => string): string {
  const often = interval === 1 ? `Every ${every}` : `Every ${interval} ${every}s`;
  return [often, weekdays.length > 0 && `on ${weekdays.map(label).join(', ')}`, until && `until ${dayText(until)}`].filter(Boolean).join(' ');
}

function SeriesView({ id }: Readonly<{ id: string }>) {
  const { api, home, open } = useDesk('series');
  const { definition } = usePortal();
  const confirm = useConfirm();
  const { data, error, reload } = useApi<SeriesPage>(api(`series/${id}`));
  const [changing, setChanging] = useState(false);
  if (!data) return <DetailPage backTo={home} backLabel="Repeating events" hero={null} loading={!error} error={error} onRetry={reload} />;
  const days = definition.modules.find((m) => m.id === 'series')!.fields.find((f) => f.key === 'weekdays')!.options!;
  const { title, active, made } = data.record.values as { title: string; active: boolean; made: number };
  const stop = async () => {
    if (!await confirm({ title: 'End it?', message: 'No more dates are added. The ones that are there stay.', confirmLabel: 'End it' })) return;
    if (await act(() => send('POST', api(`series/${id}/stop`)), 'No more dates are added.')) reload();
  };
  if (changing) {
    return (
      <Page title={`Change ${title}`} description="Every date still to come changes. People who booked hear of a new time or place.">
        <EventForm
          many plan={data.plan} submit="Change all dates" onCancel={() => setChanging(false)}
          onSave={async (plan) => {
            const { changed } = await send<{ changed: number }>('PUT', api(`series/${id}`), plan);
            notifySuccess(`Changed: ${changed}`);
            setChanging(false);
            reload();
          }}
        />
      </Page>
    );
  }
  return (
    <DetailPage
      backTo={home} backLabel="Repeating events"
      hero={(
        <DetailHero
          title={title} subtitle={ruleText(data.rule, (day) => days.find((d) => d.value === day)!.label)} chips={<StatusChip label={active ? 'Goes on' : 'Ended'} tone={active ? 'good' : 'neutral'} />}
          actions={<><Button color="inherit" variant="outlined" onClick={() => setChanging(true)}>Change all dates</Button>{active && <Button color="error" variant="outlined" onClick={() => void stop()}>End it</Button>}</>}
          stats={<><StatTile label="Added" value={made} /><StatTile label="To come" value={data.ahead.length} /></>}
        />
      )}
    >
      <Lines title="Dates to come" empty="None at the moment.">
        {data.ahead.map((e) => (
          <Line
            key={e.id} main={<Link component="button" onClick={() => open('events', `/${e.id}`)}>{when(e.startsAt, e.timeZone)}</Link>} detail={`${e.booked} of ${e.seats} booked`} end={<Choice module="events" value={e.status} />}
          />
        ))}
      </Lines>
      {data.skipped.length > 0 && <Card title="Look at these">{data.skipped.map((s) => <div key={s}>{s}</div>)}</Card>}
    </DetailPage>
  );
}

export function SeriesSection({ title }: Readonly<{ title: string }>) {
  const { parts: [id], go, open } = useDesk('series');
  const module = usePortal().definition.modules.find((m) => m.id === 'series')!;
  if (id) return <SeriesView key={id} id={id} />;
  return (
    <Page title={title} description={module.description} actions={<Button variant="contained" color="inherit" startIcon={<Add />} onClick={() => open('events', '/new')}>New event that repeats</Button>}>
      <ModuleDataTable module={module} tableId="booking-series" onRowClick={(r) => go(`/${r.id}`)} emptyText="No event repeats yet." />
    </Page>
  );
}
