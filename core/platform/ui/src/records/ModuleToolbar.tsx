import Add from '@mui/icons-material/Add';
import Checklist from '@mui/icons-material/ChecklistOutlined';
import Search from '@mui/icons-material/Search';
import TableRows from '@mui/icons-material/TableRowsOutlined';
import ViewKanban from '@mui/icons-material/ViewKanbanOutlined';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import InputAdornment from '@mui/material/InputAdornment';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Tooltip from '@mui/material/Tooltip';
import { t } from '../i18n/texts.ts';
import type { Field, Module } from '../types.ts';
import { ChangeLogButton } from './ChangeLog.tsx';
import { ImportButton } from './ImportList.tsx';

export type ModuleView = 'table' | 'board';

type Props = Readonly<{
  module: Module;
  query: string; onQuery: (value: string) => void;
  filters: Record<string, string>; onFilter: (key: string, value: string) => void;
  deleted: boolean; onDeleted: (value: boolean) => void;
  view: ModuleView; onView: (view: ModuleView) => void;
  onCreate?: () => void;
  /** Starts choosing several records. */
  onSelect?: () => void;
  /** The list's query, for the button of its change log. */
  listed?: string;
}>;

/** Fields offered as filters: select, multiselect and boolean fields marked `filter`. */
export function filterFields(module: Module): Field[] {
  return module.fields.filter((field) => field.filter && (field.type === 'select' || field.type === 'multiselect' || field.type === 'boolean'));
}

/** Search, one filter per filterable field, "Show deleted", table/board toggle and "New". */
export function ModuleToolbar({ module, query, onQuery, filters, onFilter, deleted, onDeleted, view, onView, onCreate, onSelect, listed }: Props) {
  const searchable = module.fields.some((field) => field.search);
  return (
    <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1, alignItems: 'center' }}>
      {searchable && (
        <TextField
          placeholder={t('Search {{name}}', { name: module.name.toLowerCase() })} value={query} onChange={(event) => onQuery(event.target.value)}
          sx={{ width: { xs: '100%', sm: 220 } }}
          slotProps={{ htmlInput: { 'aria-label': t('Search {{name}}', { name: module.name }) }, input: { startAdornment: <InputAdornment position="start"><Search fontSize="small" /></InputAdornment> } }}
        />
      )}
      {filterFields(module).map((field) => (
        <TextField key={field.key} select label={field.label} value={filters[field.key] ?? ''} onChange={(event) => onFilter(field.key, event.target.value)} sx={{ minWidth: 150, '& .MuiInputLabel-root:not(.MuiInputLabel-shrink)': { maxWidth: 'calc(100% - 48px)' } }}>
          <MenuItem value="">{t('All')}</MenuItem>
          {field.type === 'boolean'
            ? [<MenuItem key="true" value="true">{t('Yes')}</MenuItem>, <MenuItem key="false" value="false">{t('No')}</MenuItem>]
            : (field.options ?? []).map((option) => <MenuItem key={option.value} value={option.value}>{option.label}</MenuItem>)}
        </TextField>
      ))}
      <Chip
        label={t('Show deleted')} variant={deleted ? 'filled' : 'outlined'} color={deleted ? 'warning' : 'default'}
        onClick={() => onDeleted(!deleted)} aria-pressed={deleted}
      />
      <Box sx={{ flexGrow: 1 }} />
      {module.boardField && !deleted && (
        <ToggleButtonGroup exclusive value={view} onChange={(_, value: ModuleView | null) => value && onView(value)} aria-label={t('View')}>
          <ToggleButton value="table" aria-label={t('Table view')}><Tooltip title={t('Table')}><TableRows fontSize="small" /></Tooltip></ToggleButton>
          <ToggleButton value="board" aria-label={t('Board view')}><Tooltip title={t('Board')}><ViewKanban fontSize="small" /></Tooltip></ToggleButton>
        </ToggleButtonGroup>
      )}
      {listed !== undefined && <ChangeLogButton module={module} view={listed} />}
      {listed !== undefined && !deleted && <ImportButton module={module} />}
      {onSelect && <Button color="inherit" startIcon={<Checklist />} onClick={onSelect}>{t('Select')}</Button>}
      {onCreate && <Button variant="contained" color="inherit" startIcon={<Add />} onClick={onCreate} disabled={deleted}>{t('New {{record}}', { record: module.singular.toLowerCase() })}</Button>}
    </Stack>
  );
}
