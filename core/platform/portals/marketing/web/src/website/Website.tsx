/** Website campaigns: bars, pop-ups, cards, banners and full pages, the seasonal looks, their leads, and the script with its safety switch. */
import { DataTable, EventCalendar, SectionHeader, UrlTabs, useApi, useParam, usePortal, type CalEvent, type DataColumn } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { Loading, Problem, Status } from '../common.tsx';
import { campaignsPath, KINDS, shownState, type WebCampaign } from './api.ts';
import { CampaignDialog } from './CampaignDialog.tsx';
import { CampaignPage } from './CampaignPage.tsx';
import { Leads } from './Leads.tsx';
import { Safety } from './Safety.tsx';
import { ToFix } from './ToFix.tsx';
import { TryIt } from './TryIt.tsx';

const STATES = [
  { value: 'draft', label: 'Draft' }, { value: 'waiting', label: 'Waiting for approval' }, { value: 'scheduled', label: 'Scheduled' }, { value: 'live', label: 'Live' }, { value: 'paused', label: 'Paused' }, { value: 'ended', label: 'Ended' },
];
const COLUMNS: DataColumn<WebCampaign>[] = [
  { field: 'name', header: 'Name', hideable: false },
  { field: 'kind', header: 'What it is', type: 'enum', options: Object.entries(KINDS).map(([value, label]) => ({ value, label })) },
  { field: 'state', header: 'State', type: 'enum', options: STATES, render: (c) => <Status value={shownState(c.state)} /> },
  { field: 'from', header: 'From', type: 'datetime' },
  { field: 'until', header: 'Until', type: 'datetime' },
  { field: 'priority', header: 'Priority', type: 'number', align: 'right', hidden: true },
  { field: 'figures.views', header: 'Views', type: 'number', align: 'right' },
  { field: 'figures.clicks', header: 'Clicks', type: 'number', align: 'right' },
  { field: 'figures.leads', header: 'Leads', type: 'number', align: 'right' },
  { field: 'figures.rate', header: 'Success %', type: 'number', align: 'right' },
];

/** The first and last days, for the calendar. */
export const daysOf = (items: WebCampaign[]): CalEvent[] => items.flatMap((c) => [
  ...(c.from ? [{ id: `${c.id} from`, title: `${c.name} starts`, start: c.from, done: c.state !== 'scheduled' }] : []),
  ...(c.until ? [{ id: `${c.id} until`, title: `${c.name} ends`, start: c.until, done: c.state === 'ended' }] : []),
]);

export function Website({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const list = useApi<{ items: WebCampaign[] }>(campaignsPath(org.slug));
  const [open, setOpen] = useParam('web');
  const [adding, setAdding] = useState<string | null>(null);

  if (open) {
    return (
      <CampaignPage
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
  const waiting = list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  const items = list.data?.items;
  const table = (looks: boolean) => (items ? (
      <DataTable
        tableId={looks ? 'web-looks' : 'web-campaigns'}
        ariaLabel={looks ? 'Seasonal looks' : 'Website campaigns'}
        columns={COLUMNS}
        rows={items.filter((c) => (c.kind === 'look') === looks)}
        getRowId={(c) => c.id}
        rowLabel={(c) => c.name}
        onRowClick={(c) => setOpen(c.id)}
        emptyText={looks ? 'No seasonal looks yet. One gives the website a colour and a ribbon for some days, every year if you like.' : 'No website campaigns yet.'}
      />
    ) : waiting);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Bars, pop-ups, corner cards, banners, full pages and seasonal looks on your own website. One script shows them and counts what people do."
        actions={(
          <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
            <Button color="inherit" variant="outlined" onClick={() => setAdding('look')}>New seasonal look</Button>
            <Button variant="contained" onClick={() => setAdding('popup')}>New campaign</Button>
          </Stack>
        )}
      />
      <UrlTabs
        label="Website pages"
        items={[
          { value: 'campaigns', label: 'Campaigns', content: table(false) },
          { value: 'looks', label: 'Seasonal looks', content: table(true) },
          { value: 'leads', label: 'Leads', content: <Leads /> },
          { value: 'calendar', label: 'Calendar', content: items ? <EventCalendar events={daysOf(items)} onEventClick={(e) => setOpen(e.id.split(' ')[0]!)} /> : waiting },
          { value: 'try', label: 'Try it', content: items ? <TryIt campaigns={items} onOpen={setOpen} /> : waiting },
          { value: 'fix', label: 'To fix', content: <ToFix onOpen={setOpen} /> },
          { value: 'setup', label: 'Script and safety', content: <Safety /> },
        ]}
      />
      {adding && (
        <CampaignDialog
          campaign={null}
          kind={adding}
          onClose={() => setAdding(null)}
          onDone={(c) => {
            setAdding(null);
            setOpen(c.id);
          }}
        />
      )}
    </Stack>
  );
}
