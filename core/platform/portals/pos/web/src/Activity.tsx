/** Who did what across the counter: bills, refunds, orders, shifts, PINs, devices and settings, the newest first. */
import { dateTimeText, useApi, withQuery } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import type { Log } from './api.ts';
import { Line, Lines, Loaded, named, Page, Picker, useDesk } from './common.tsx';

const ABOUT = [
  { value: '', label: 'Everything' }, { value: 'sales', label: 'Bills' }, { value: 'refunds', label: 'Refunds and voids' }, { value: 'orders', label: 'Orders' },
  { value: 'items', label: 'Items' }, { value: 'shifts', label: 'Shifts' }, { value: 'staff', label: 'Staff' }, { value: 'devices', label: 'Devices' }, { value: 'settings', label: 'Settings' },
];

export function Activity({ title }: Readonly<{ title: string }>) {
  const desk = useDesk();
  const [about, setAbout] = useState('');
  const [who, setWho] = useState('');
  // The start of each page that was opened, the newest first.
  const [pages, setPages] = useState<number[]>([0]);
  const from = pages[pages.length - 1]!;
  const log = useApi<Log>(desk.boss ? withQuery(desk.url('activity'), new URLSearchParams({ about, who: who.trim(), before: String(from) }).toString()) : null);
  if (!desk.boss) return <Page title={title}><Alert severity="info">Only owners and admins read the activity log.</Alert></Page>;
  return (
    <Page title={title} description="Who did what across the counter. The portal writes this itself; nobody can change it.">
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Picker label="About" value={about} options={ABOUT} onChange={(v) => { setAbout(v); setPages([0]); }} />
        <TextField size="small" label="Done by (email)" value={who} onChange={(e) => { setWho(e.target.value); setPages([0]); }} />
      </Stack>
      <Loaded state={log}>
        {({ lines, next }) => (
          <>
            <Lines title="Activity" empty="Nothing was done yet.">
              {lines.map((l, i) => <Line key={`${l.at}-${i}`} main={l.text} detail={`${named(ABOUT, l.about)} · ${l.who} · ${dateTimeText(new Date(l.at))}`} />)}
            </Lines>
            <Stack direction="row" spacing={1}>
              <Button disabled={pages.length === 1} onClick={() => setPages(pages.slice(0, -1))}>Newer</Button>
              <Button disabled={next === 0} onClick={() => setPages([...pages, next])}>Older</Button>
            </Stack>
          </>
        )}
      </Loaded>
    </Page>
  );
}
