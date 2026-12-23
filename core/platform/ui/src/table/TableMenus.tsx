import BookmarkBorder from '@mui/icons-material/BookmarkBorderOutlined';
import Check from '@mui/icons-material/Check';
import Download from '@mui/icons-material/FileDownloadOutlined';
import ViewColumn from '@mui/icons-material/ViewColumnOutlined';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Divider from '@mui/material/Divider';
import ListItemIcon from '@mui/material/ListItemIcon';
import ListItemText from '@mui/material/ListItemText';
import ListSubheader from '@mui/material/ListSubheader';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { t } from '../i18n/texts.ts';
import { FormDialog } from '../kit/FormDialog.tsx';
import type { DataColumn, SavedView } from './model.ts';

/**
 * The saved views of a table: apply one, save the current setup as a view, update, delete or open by default the open
 * one.
 */
export function ViewsMenu({ views, active, modified, onApply, onSave, onUpdate, onDefault, onDelete, onReset }: Readonly<{
  views: readonly SavedView[];
  active: SavedView | null;
  modified: boolean;
  onApply: (view: SavedView) => void;
  onSave: (name: string) => Promise<void>;
  onUpdate: () => Promise<void>;
  /** Makes the open view the one the table opens with (or stops it). */
  onDefault: () => Promise<void>;
  onDelete: () => Promise<void>;
  onReset: () => void;
}>) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState('');
  const [nameError, setNameError] = useState('');
  const close = () => setAnchor(null);
  const label = active ? (modified ? t('{{view}} (changed)', { view: active.name }) : active.name) : t('Views');

  return (
    <>
      <Button color="inherit" variant="outlined" startIcon={<BookmarkBorder fontSize="small" />} onClick={(e) => setAnchor(e.currentTarget)} aria-haspopup="menu" aria-label={t('Saved views: {{label}}', { label })} sx={{ maxWidth: 220 }}>
        <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{label}</span>
      </Button>
      <Menu anchorEl={anchor} open={anchor !== null} onClose={close}>
        <ListSubheader>{t('Saved views')}</ListSubheader>
        {views.length === 0 && <MenuItem disabled>{t('No saved views yet')}</MenuItem>}
        {views.map((view) => (
          <MenuItem key={view.id} selected={view.id === active?.id} onClick={() => { onApply(view); close(); }}>
            <ListItemIcon>{view.id === active?.id ? <Check fontSize="small" /> : null}</ListItemIcon>
            <ListItemText secondary={view.isDefault ? t('Opens by default') : undefined}>{view.name}</ListItemText>
          </MenuItem>
        ))}
        <Divider />
        <MenuItem onClick={() => { setName(''); setNameError(''); setNaming(true); close(); }}>{t('Save current view as…')}</MenuItem>
        {active && modified && <MenuItem onClick={() => { void onUpdate(); close(); }}>{t('Update “{{view}}”', { view: active.name })}</MenuItem>}
        {active && <MenuItem onClick={() => { void onDefault(); close(); }}>{active.isDefault ? t('Stop opening by default') : t('Open by default')}</MenuItem>}
        {active && <MenuItem onClick={() => { void onDelete(); close(); }} sx={{ color: 'error.main' }}>{t('Delete “{{view}}”', { view: active.name })}</MenuItem>}
        <MenuItem onClick={() => { onReset(); close(); }}>{t('Reset to default')}</MenuItem>
      </Menu>
      {naming && (
        <FormDialog
          title={t('Save view')}
          description={t('Saves the search, filters, sort, columns and page size, for you only.')}
          submitLabel={t('Save view')}
          maxWidth="xs"
          onClose={() => setNaming(false)}
          onSubmit={async () => {
            const trimmed = name.trim();
            if (!trimmed) { setNameError(t('Give the view a name.')); return; }
            if (trimmed.length > 60) { setNameError(t('Keep the name under 60 characters.')); return; }
            if (views.some((v) => v.name.toLowerCase() === trimmed.toLowerCase())) { setNameError(t('A view with that name exists.')); return; }
            await onSave(trimmed);
            setNaming(false);
          }}
        >
          <TextField label={t('Name')} value={name} onChange={(e) => setName(e.target.value)} error={Boolean(nameError)} helperText={nameError || ' '} autoFocus required fullWidth />
        </FormDialog>
      )}
    </>
  );
}

/** Which columns show, and the row density. */
export function ColumnsMenu<T>({ columns, hidden, onToggle, onReset, compact, onCompact }: Readonly<{
  columns: readonly DataColumn<T>[];
  hidden: ReadonlySet<string>;
  onToggle: (field: string) => void;
  onReset: () => void;
  compact: boolean;
  onCompact: (compact: boolean) => void;
}>) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const hideable = columns.filter((c) => c.hideable !== false && c.type !== 'actions');
  return (
    <>
      <Button color="inherit" variant="outlined" startIcon={<ViewColumn fontSize="small" />} onClick={(e) => setAnchor(e.currentTarget)} aria-haspopup="menu">{t('Columns')}</Button>
      <Menu anchorEl={anchor} open={anchor !== null} onClose={() => setAnchor(null)} slotProps={{ paper: { sx: { maxHeight: 420 } } }}>
        <ListSubheader>{t('Show columns')}</ListSubheader>
        {hideable.map((column) => (
          <MenuItem key={column.field} onClick={() => onToggle(column.field)} role="menuitemcheckbox" aria-checked={!hidden.has(column.field)}>
            <Checkbox edge="start" checked={!hidden.has(column.field)} tabIndex={-1} disableRipple slotProps={{ input: { 'aria-hidden': true } }} sx={{ py: 0 }} />
            <ListItemText>{column.header}</ListItemText>
          </MenuItem>
        ))}
        <Divider />
        <MenuItem onClick={() => onCompact(!compact)} role="menuitemcheckbox" aria-checked={compact}>
          <Checkbox edge="start" checked={compact} tabIndex={-1} disableRipple slotProps={{ input: { 'aria-hidden': true } }} sx={{ py: 0 }} />
          <ListItemText>{t('Compact rows')}</ListItemText>
        </MenuItem>
        <MenuItem onClick={() => { onReset(); setAnchor(null); }}>{t('Reset columns')}</MenuItem>
      </Menu>
    </>
  );
}

export type ExportScope = 'page' | 'all' | 'selected';
export type ExportFormat = 'csv' | 'xlsx' | 'pdf';

/** Download the page, the selected rows or every matching row, as CSV, Excel or PDF (the Print dialog). */
export function ExportMenu({ total, pageCount, selectedCount, formats, busy, onExport }: Readonly<{
  total: number;
  pageCount: number;
  selectedCount: number;
  formats: readonly ExportFormat[];
  busy: boolean;
  onExport: (scope: ExportScope, format: ExportFormat) => void;
}>) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const names: Record<ExportFormat, string> = { csv: 'CSV', xlsx: 'Excel', pdf: 'PDF' };
  const item = (scope: ExportScope, format: ExportFormat, text: string) => (
    <MenuItem key={`${scope}-${format}`} onClick={() => { setAnchor(null); onExport(scope, format); }}>{text}</MenuItem>
  );
  return (
    <>
      <Button color="inherit" variant="outlined" startIcon={<Download fontSize="small" />} onClick={(e) => setAnchor(e.currentTarget)} disabled={busy || total === 0} aria-haspopup="menu">
        {busy ? t('Exporting…') : t('Export')}
      </Button>
      <Menu anchorEl={anchor} open={anchor !== null} onClose={() => setAnchor(null)}>
        {formats.flatMap((format) => [
          <ListSubheader key={`${format}-title`}>{names[format]}</ListSubheader>,
          ...(selectedCount > 0 ? [item('selected', format, t('{{format}}: selected rows ({{count}})', { format: names[format], count: selectedCount }))] : []),
          item('page', format, t('{{format}}: this page ({{count}})', { format: names[format], count: pageCount })),
          item('all', format, t('{{format}}: all {{count}} matching', { format: names[format], count: total })),
        ])}
      </Menu>
    </>
  );
}

/** Pick rows From–To of the whole view (in its sort order), for actions on more rows than one page shows. */
export function SelectRowsDialog({ total, onSelect, onClose }: Readonly<{ total: number; onSelect: (from: number, to: number) => void; onClose: () => void }>) {
  const [from, setFrom] = useState('1');
  const [to, setTo] = useState(String(Math.min(total, 100)));
  const [errors, setErrors] = useState<{ from?: string; to?: string }>({});
  return (
    <FormDialog
      title={t('Select rows')}
      description={t('Rows are counted in the order the table shows them, 1 to {{total}}.', { total })}
      submitLabel={t('Select')}
      maxWidth="xs"
      onClose={onClose}
      onSubmit={() => {
        const a = Number(from);
        const b = Number(to);
        const next: { from?: string; to?: string } = {};
        if (!Number.isInteger(a) || a < 1 || a > total) next.from = t('A row from 1 to {{total}}.', { total });
        if (!Number.isInteger(b) || b < 1 || b > total) next.to = t('A row from 1 to {{total}}.', { total });
        else if (!next.from && b < a) next.to = t('Not before From.');
        setErrors(next);
        if (next.from || next.to) return;
        onSelect(a, b);
      }}
    >
      <Stack direction="row" spacing={1}>
        <TextField label={t('From row')} type="number" value={from} onChange={(e) => setFrom(e.target.value)} error={Boolean(errors.from)} helperText={errors.from ?? ' '} slotProps={{ htmlInput: { min: 1, max: total } }} fullWidth />
        <TextField label={t('To row')} type="number" value={to} onChange={(e) => setTo(e.target.value)} error={Boolean(errors.to)} helperText={errors.to ?? ' '} slotProps={{ htmlInput: { min: 1, max: total } }} fullWidth />
      </Stack>
    </FormDialog>
  );
}
