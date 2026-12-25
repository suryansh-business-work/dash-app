/** Pieces every Support page shares: loading and error states, the `?id=` detail parameter, labels and chips. */
import {
  dates, type Field, fileUrl, type FileValue, formatDate, FormRecordInput, FormText, plainTextOf, RichTextEditor, RichTextView, StatusChip, type Tone, useFormField, usePortal,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { Fragment, type ReactNode } from 'react';

// Loading, error and empty states are the shared kit's; re-exported so the pages keep importing them from here.
import { Empty, Loading, Problem, useParam } from '@dashapp/platform-ui';

export { Empty, Loading, Problem, useParam };

export type Option = { value: string; label: string };
export const labelOf = (options: readonly Option[], value: unknown): string =>
  options.find((o) => o.value === value)?.label ?? (typeof value === 'string' ? value : '—');

export const TICKET_STATUSES: Option[] = [
  { value: 'open', label: 'Open' },
  { value: 'waiting-on-customer', label: 'Waiting on customer' },
  { value: 'resolved', label: 'Resolved' },
  { value: 'closed', label: 'Closed' },
];
export const PRIORITIES: Option[] = [
  { value: 'low', label: 'Low' },
  { value: 'medium', label: 'Medium' },
  { value: 'high', label: 'High' },
  { value: 'urgent', label: 'Urgent' },
];
export const CHANNELS: Option[] = [
  { value: 'email', label: 'Email' },
  { value: 'phone', label: 'Phone' },
  { value: 'whatsapp', label: 'WhatsApp' },
  { value: 'chat', label: 'Chat' },
  { value: 'web-form', label: 'Web form' },
  { value: 'app', label: 'App' },
];

const TONES: Record<string, Tone> = {
  open: 'info', 'waiting-on-customer': 'warn', resolved: 'good', closed: 'neutral',
  pending: 'warn', contacted: 'good',
  waiting: 'warn', active: 'info',
  new: 'info', converted: 'good', ignored: 'neutral',
  'in-review': 'warn',
  draft: 'neutral', published: 'good',
  queued: 'warn', sending: 'warn', sent: 'good', failed: 'bad',
  acknowledged: 'warn', online: 'good',
  approved: 'good', denied: 'bad', withdrawn: 'neutral',
  paid: 'good', refunded: 'good', 'refund-processing': 'warn', 'refund-failed': 'bad', 'partly-refunded': 'info',
  low: 'neutral', medium: 'info', high: 'warn', urgent: 'bad',
  met: 'good', late: 'bad', overdue: 'bad', 'due-soon': 'warn', 'on-track': 'info',
};
const LABELS: Record<string, string> = {
  'waiting-on-customer': 'Waiting on customer', 'in-review': 'In review', 'due-soon': 'Due soon', 'on-track': 'On track',
  'refund-processing': 'Refund on its way', 'refund-failed': 'Refund failed', 'partly-refunded': 'Partly refunded',
};
const title = (v: string) => LABELS[v] ?? v.charAt(0).toUpperCase() + v.slice(1);

/** A status, priority or response-time state as a coloured chip. */
export function Chip({ value }: Readonly<{ value: unknown }>) {
  if (typeof value !== 'string' || !value) return <StatusChip label="—" />;
  return <StatusChip label={title(value)} tone={TONES[value] ?? 'neutral'} />;
}

export const SLA_TEXT: Record<string, string> = {
  met: 'First reply on time', late: 'First reply was late', overdue: 'First reply overdue', 'due-soon': 'First reply due soon', 'on-track': 'On track', none: 'No response time',
};

/** Where a ticket stands against its time to resolve. */
export const RESOLUTIONS: Option[] = [
  { value: 'overdue', label: 'Overdue' }, { value: 'due-soon', label: 'Due soon' }, { value: 'on-track', label: 'On track' },
  { value: 'met', label: 'Finished on time' }, { value: 'late', label: 'Finished late' }, { value: 'none', label: 'No promise' },
];

/** A select over `options`, with an "All" choice when `all` is given (for list filters). */
export function SelectField({ label, value, onChange, options, all, error, disabled }: Readonly<{
  label: string;
  value: string;
  onChange: (value: string) => void;
  options: readonly Option[];
  all?: string;
  error?: string;
  disabled?: boolean;
}>) {
  return (
    <TextField select label={label} value={value} onChange={(e) => onChange(e.target.value)} size="small" fullWidth error={Boolean(error)} helperText={error} disabled={disabled}>
      {all !== undefined && <MenuItem value="">{all}</MenuItem>}
      {options.map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
    </TextField>
  );
}

const ATTACHMENTS: Field = { key: 'attachments', label: 'Files', type: 'file', multiple: true, help: 'Photos, PDFs and other files, up to 10.' };

/** The files of a message of `module` (`attachments` in its form), uploaded as soon as they are picked. */
export const Attach = ({ module }: Readonly<{ module: string }>) => <FormRecordInput field={ATTACHMENTS} module={module} />;

const PHOTOS: Field = { key: 'photos', label: 'Pictures', type: 'file', multiple: true, accept: ['image/*'], help: 'Up to 5 pictures.' };
/** The pictures of an urgent alert. */
export const AttachPhotos = () => <FormRecordInput field={PHOTOS} module="sos-alerts" />;

/** A message with formatting in a form; its value is HTML, which the server cleans. */
export function FormRich({ name, label, hint, disabled }: Readonly<{ name: string; label: string; hint?: string; disabled?: boolean }>) {
  const { value, onChange, error } = useFormField<string>(name);
  return <RichTextEditor label={label} value={value} onChange={onChange} maxLength={10000} disabled={disabled} error={Boolean(error)} helperText={error ?? hint} />;
}

const MARKS: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;' };
/** What stands in the rich editor with plain `words` after it, as paragraphs of their own. */
export const withWords = (html: string, words: string): string =>
  (plainTextOf(html).trim() ? html : '') + words.split(/\n{2,}/).map((part) => `<p>${part.replace(/[&<>]/g, (c) => MARKS[c]!).replaceAll('\n', '<br>')}</p>`).join('');

/** The files a record's field holds. */
export const filesOf = (v: unknown): FileValue[] =>
  Array.isArray(v) ? v.filter((f): f is FileValue => typeof f === 'object' && f !== null && typeof (f as FileValue).id === 'string') : [];

/** A message's files: pictures as small previews, the rest by name. */
export function Files({ files }: Readonly<{ files: FileValue[] }>) {
  const { org } = usePortal();
  if (!files.length) return null;
  return (
    <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap', mt: 0.5 }}>
      {files.map((f) => (
        <Link key={f.id} href={fileUrl(org.slug, f.id)} target="_blank" rel="noreferrer" variant="caption">
          {(f.mime ?? '').startsWith('image/')
            ? <Box component="img" src={fileUrl(org.slug, f.id)} alt={f.name || 'Picture'} sx={{ height: 72, maxWidth: 160, objectFit: 'cover', borderRadius: 1, display: 'block' }} />
            : f.name || 'File'}
        </Link>
      ))}
    </Box>
  );
}

/** The words of a message: with their formatting when it has any. */
export function Words({ body, html }: Readonly<{ body: string; html?: string | null }>) {
  if (html) return <Box sx={{ typography: 'body2', overflowWrap: 'anywhere' }}><RichTextView html={html} /></Box>;
  return <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{body}</Typography>;
}

function dayName(key: string, at: string): string {
  const today = dates.todayKey();
  if (key === today) return 'Today';
  return key === dates.addDays(today, -1) ? 'Yesterday' : formatDate(at);
}

/** A conversation with the day above the first message of each day, in the reader's own time. */
export function ByDay<T extends { id: string }>({ items, at, children }: Readonly<{ items: readonly T[]; at: (item: T) => string; children: (item: T) => ReactNode }>) {
  let last = '';
  return items.map((item) => {
    const key = dates.todayKey(new Date(at(item)));
    const first = key !== last;
    last = key;
    return (
      <Fragment key={item.id}>
        {first && (
          <Box role="separator" aria-label={dayName(key, at(item))} sx={{ display: 'flex', alignItems: 'center', gap: 1, typography: 'caption', color: 'text.secondary', '&::before, &::after': { content: '""', flex: 1, borderTop: 1, borderColor: 'divider' } }}>
            {dayName(key, at(item))}
          </Box>
        )}
        {children(item)}
      </Fragment>
    );
  });
}

/** Whether what was written at `at` was on screen when the other side last looked (`seen`). */
export const wasRead = (at: string, seen: unknown): boolean => typeof seen === 'string' && Date.parse(at) <= Date.parse(seen);

/** One message of a thread: who, when, what, its files and whether the other side opened it, with notes and system lines set apart. */
export function Message({ who, when, body, html, kind, files = [], read = false }: Readonly<{ who: string; when: string; body: string; html?: string; kind: 'mine' | 'theirs' | 'note' | 'system'; files?: FileValue[]; read?: boolean }>) {
  const bg = { mine: 'action.selected', theirs: 'background.paper', note: 'warning.light', system: 'action.hover' }[kind];
  return (
    <Box sx={{ alignSelf: kind === 'mine' ? 'flex-end' : kind === 'system' ? 'center' : 'flex-start', maxWidth: '85%', bgcolor: bg, border: 1, borderColor: 'divider', borderRadius: 1, px: 1.5, py: 1 }}>
      <Typography variant="caption" color="text.secondary" component="div">
        {who}{kind === 'note' ? ' · internal note' : ''} · {when}{read ? ' · Read' : ''}
      </Typography>
      <Words body={body} html={html} />
      <Files files={files} />
    </Box>
  );
}

/** Name, then phone and email side by side: who called. */
export function CallerFields() {
  return (
    <>
      <FormText name="name" label="Name" size="small" />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <FormText name="phone" label="Phone" size="small" />
        <FormText name="email" label="Email" size="small" />
      </Stack>
    </>
  );
}
