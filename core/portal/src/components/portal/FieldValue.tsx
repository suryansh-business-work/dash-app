import { Chip, Link, Stack, Typography } from '@mui/material';
import { optionLabel, type ModuleField } from '../../../server/portals/types.ts';
import { formatDay, formatDateTime } from '../../dates.tsx';
import { monoFont } from '../../theme.ts';
import type { RecordValue } from './api.ts';
import { formatValue } from './chartTheme.ts';

const dash = <Typography component="span" color="text.secondary">—</Typography>;

/** Read-only display of one record value, by field type. */
export function FieldValue({ field, value }: Readonly<{ field: ModuleField; value: RecordValue | undefined }>) {
  if (value === null || value === undefined || value === '') return dash;
  if (typeof value === 'object' && !Array.isArray(value)) {
    return value.saved ? <Typography component="span" sx={{ fontFamily: monoFont, fontSize: 13 }}>secret {value.hint}</Typography> : dash;
  }
  if (Array.isArray(value)) {
    if (value.length === 0) return dash;
    return (
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>
        {value.map((item) => <Chip key={item} size="small" variant="outlined" label={field.type === 'multiselect' ? optionLabel(field, item) : item} />)}
      </Stack>
    );
  }
  if (typeof value === 'boolean') return <span>{value ? 'Yes' : 'No'}</span>;
  if (typeof value === 'number') return <span style={{ fontVariantNumeric: 'tabular-nums' }}>{formatValue(value, field.type === 'currency' ? 'currency' : 'number', field.currency)}</span>;
  switch (field.type) {
    case 'select': return <Chip size="small" label={optionLabel(field, value)} />;
    case 'date': return <span>{formatDay(value)}</span>;
    case 'datetime': return <span>{formatDateTime(new Date(value))}</span>;
    case 'email': return <Link href={`mailto:${value}`} onClick={(event) => event.stopPropagation()}>{value}</Link>;
    case 'url': return <Link href={value} target="_blank" rel="noopener noreferrer" onClick={(event) => event.stopPropagation()}>{value.replace(/^https?:\/\//, '').slice(0, 40)}</Link>;
    case 'longtext': return <span title={value}>{value.length > 80 ? `${value.slice(0, 80)}…` : value}</span>;
    default: return <span>{value}</span>;
  }
}
