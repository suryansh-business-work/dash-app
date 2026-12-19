import Add from '@mui/icons-material/Add';
import DeleteOutline from '@mui/icons-material/DeleteOutlineOutlined';
import { Box, Button, Checkbox, FormControlLabel, IconButton, MenuItem, Stack, TextField, Tooltip, Typography } from '@mui/material';
import { useId, type Ref } from 'react';
import type { DnsRecord } from '../../../server/catalog/index.ts';

const TYPES: DnsRecord['type'][] = ['A', 'AAAA', 'CNAME', 'TXT', 'MX'];

function parse(value: string): DnsRecord[] {
  try {
    const parsed: unknown = JSON.parse(value || '[]');
    return Array.isArray(parsed) ? (parsed as DnsRecord[]) : [];
  } catch {
    return [];
  }
}

type Props = Readonly<{ label: string; help: string; value: string; onChange: (value: string) => void; error?: string; groupRef?: Ref<HTMLElement> }>;

/** Edits a list of DNS records stored as JSON. The records share one message, so a wrong one puts the focus on the whole group, which reads it out. */
export function RecordsEditor({ label, help, value, onChange, error, groupRef }: Props) {
  const id = useId();
  const records = parse(value);
  const update = (next: DnsRecord[]) => onChange(JSON.stringify(next));
  const patch = (index: number, changes: Partial<DnsRecord>) => update(records.map((record, i) => (i === index ? { ...record, ...changes } : record)));

  return (
    <Box ref={groupRef} tabIndex={-1} role="group" aria-labelledby={`${id}-label`} aria-describedby={`${id}-help`} sx={{ gridColumn: '1 / -1' }}>
      <Typography id={`${id}-label`} variant="subtitle2">{label}</Typography>
      <Typography id={`${id}-help`} variant="caption" color={error ? 'error' : 'text.secondary'} sx={{ display: 'block', mb: 1 }}>{error ?? help}</Typography>
      <Stack spacing={1}>
        {records.map((record, index) => (
          <Stack key={index} direction={{ xs: 'column', md: 'row' }} spacing={1} sx={{ alignItems: { md: 'center' } }}>
            <TextField select label="Type" value={record.type} onChange={(event) => patch(index, { type: event.target.value as DnsRecord['type'], proxied: false })} sx={{ width: 110 }}>
              {TYPES.map((type) => <MenuItem key={type} value={type}>{type}</MenuItem>)}
            </TextField>
            <TextField label="Name" value={record.name} onChange={(event) => patch(index, { name: event.target.value })} sx={{ flex: 1 }} placeholder="_dmarc.mail.example.com" />
            <TextField label="Value" value={record.content} onChange={(event) => patch(index, { content: event.target.value })} sx={{ flex: 2 }} />
            {record.type === 'MX' && (
              <TextField label="Priority" type="number" value={record.priority ?? 10} onChange={(event) => patch(index, { priority: Number(event.target.value) })} sx={{ width: 100 }} />
            )}
            <FormControlLabel
              control={<Checkbox size="small" checked={record.proxied} disabled={record.type === 'TXT' || record.type === 'MX'} onChange={(event) => patch(index, { proxied: event.target.checked })} />}
              label="Proxied"
            />
            <Tooltip title="Remove record">
              <IconButton onClick={() => update(records.filter((_, i) => i !== index))} aria-label={`Remove record ${index + 1}`}><DeleteOutline fontSize="small" /></IconButton>
            </Tooltip>
          </Stack>
        ))}
        <Box>
          <Button startIcon={<Add />} onClick={() => update([...records, { type: 'TXT', name: '', content: '', proxied: false }])}>Add record</Button>
        </Box>
      </Stack>
    </Box>
  );
}
