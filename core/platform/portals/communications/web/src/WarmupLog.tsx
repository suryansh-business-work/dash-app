/** Every mail and answer the pool tried to send, and where the receiving mailbox found it. */
import { DataTable, request, StatusChip, usePortal, type ColumnFilter, type DataColumn, type FetchRows, type Tone } from '@dashapp/platform-ui';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useCallback, useState } from 'react';
import { logPath, type LogPage, type LogRow, type Placement } from './warmupApi.ts';

const STATUS_TONE: Record<LogRow['status'], Tone> = { sent: 'good', failed: 'bad', skipped: 'warn' };
const PLACEMENT: Record<Placement, [string, Tone]> = {
  pending: ['Waiting', 'info'], inbox: ['Inbox', 'good'], promotions: ['Promotions', 'warn'], 'other-tab': ['Another tab', 'warn'], spam: ['Spam', 'bad'], 'not-found': ['Never arrived', 'bad'],
};
const MENUS: Array<[string, string, Array<[string, string]>]> = [
  ['kind', 'Kind', [['send', 'New mails'], ['reply', 'Answers']]],
  ['status', 'Status', [['sent', 'Sent'], ['failed', 'Failed'], ['skipped', 'Skipped']]],
  ['placement', 'Where it landed', Object.entries(PLACEMENT).map(([value, [label]]) => [value, label])],
];

/** What the receiver did with a mail it found, in words. */
export function didWith(r: LogRow): string {
  const done = [r.opened && 'opened', r.rescued && 'moved out of spam', r.important && 'marked important', r.replied && 'answered'].filter(Boolean);
  return done.join(' · ') || '—';
}

const COLUMNS: DataColumn<LogRow>[] = ([
  { field: 'sentAt', header: 'When', type: 'datetime' },
  { field: 'kind', header: 'Kind', value: (r) => (r.kind === 'send' ? 'New mail' : 'Answer') },
  { field: 'fromEmail', header: 'From', minWidth: 180 },
  { field: 'toEmail', header: 'To', minWidth: 180 },
  { field: 'subject', header: 'Subject', minWidth: 200, sortable: false },
  { field: 'status', header: 'Status', render: (r) => <StatusChip label={r.status[0]!.toUpperCase() + r.status.slice(1)} tone={STATUS_TONE[r.status]} /> },
  { field: 'placement', header: 'Landed', render: (r) => (r.status === 'sent' ? <StatusChip label={PLACEMENT[r.placement][0]} tone={PLACEMENT[r.placement][1]} /> : '—') },
  { field: 'did', header: 'Receiver did', value: didWith, sortable: false },
  { field: 'error', header: 'Problem', value: (r) => r.error || '—', sortable: false },
] satisfies DataColumn<LogRow>[]).map((c) => ({ filterable: false, ...c }));

export function WarmupLog() {
  const { org } = usePortal();
  const [chosen, setChosen] = useState<Record<string, string>>({ kind: '', status: '', placement: '' });
  const external: ColumnFilter[] = [{ field: 'menus', op: 'eq', value: JSON.stringify(chosen) }];
  const fetchRows = useCallback<FetchRows<LogRow>>(async (q, signal) => {
    const menus = JSON.parse(String(q.filters[0]!.value)) as Record<string, string>;
    const query: Record<string, string> = { ...menus, search: q.search, page: String(q.page), pageSize: String(q.pageSize) };
    if (q.sort) Object.assign(query, { sort: q.sort.field, dir: q.sort.dir });
    const page = await request<LogPage>(logPath(org.slug, query), { signal });
    return { rows: page.items, total: page.total };
  }, [org.slug]);
  return (
    <Stack spacing={1.5}>
      <Stack direction="row" sx={{ gap: 1.5, flexWrap: 'wrap' }}>
        {MENUS.map(([key, label, options]) => (
          <TextField key={key} select size="small" label={label} value={chosen[key]} onChange={(e) => setChosen({ ...chosen, [key]: e.target.value })} sx={{ minWidth: 180 }}>
            <MenuItem value="">All</MenuItem>
            {options.map(([value, text]) => <MenuItem key={value} value={value}>{text}</MenuItem>)}
          </TextField>
        ))}
      </Stack>
      <DataTable<LogRow>
        tableId="communications.warmup-log" ariaLabel="Warm-up log" columns={COLUMNS} fetchRows={fetchRows} externalFilters={external} getRowId={(r) => r.id}
        aiSearch={false} searchPlaceholder="Address, subject or problem" emptyText="Nothing was sent yet. The log fills once a mailbox is switched on."
      />
    </Stack>
  );
}
