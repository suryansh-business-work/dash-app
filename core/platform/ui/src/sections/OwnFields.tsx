import Add from '@mui/icons-material/Add';
import Close from '@mui/icons-material/Close';
import Edit from '@mui/icons-material/EditOutlined';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import FormControlLabel from '@mui/material/FormControlLabel';
import IconButton from '@mui/material/IconButton';
import MenuItem from '@mui/material/MenuItem';
import Skeleton from '@mui/material/Skeleton';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { newerOf, orgApi, request, useApi } from '../api.ts';
import { usePortal } from '../context.ts';
import { notifySuccess } from '../feedback/notify.tsx';
import { RepeatingRows, type RowHelpers } from '../forms/RepeatingRows.tsx';
import { msg, t, tn } from '../i18n/texts.ts';
import { Card } from '../kit/display.tsx';
import { FormDialog } from '../kit/FormDialog.tsx';
import type { FieldOption, FieldType, OwnField, OwnFields } from '../types.ts';
import { SectionHeader } from './SectionHeader.tsx';

const FIELDS_MAX = 20;

/** What a field can be, as the editor offers it: buttons and a list are both a `select`. */
const KINDS: ReadonlyArray<{ id: string; label: string; type: FieldType; radio?: boolean }> = [
  { id: 'text', label: msg('Text'), type: 'text' },
  { id: 'longtext', label: msg('Long text'), type: 'longtext' },
  { id: 'number', label: msg('Number'), type: 'number' },
  { id: 'currency', label: msg('Amount of money'), type: 'currency' },
  { id: 'date', label: msg('Date'), type: 'date' },
  { id: 'boolean', label: msg('Yes or no'), type: 'boolean' },
  { id: 'select', label: msg('One choice from a list'), type: 'select' },
  { id: 'radio', label: msg('One choice as buttons'), type: 'select', radio: true },
  { id: 'multiselect', label: msg('Several choices'), type: 'multiselect' },
  { id: 'email', label: msg('Email address'), type: 'email' },
  { id: 'phone', label: msg('Phone number'), type: 'phone' },
  { id: 'url', label: msg('Link'), type: 'url' },
  { id: 'file', label: msg('File'), type: 'file' },
];
const kindOf = (field: OwnField) => KINDS.find((kind) => kind.type === field.type && !!kind.radio === !!field.radio);
const hasChoices = (field: OwnField) => field.type === 'select' || field.type === 'multiselect';
const BLANK: FieldOption = { value: '', label: '' };

/** The choices of one field: their names, in order. */
function Choices({ field, helpers, error }: Readonly<{ field: OwnField; helpers: RowHelpers<OwnField>; error?: string }>) {
  const options = field.options ?? [];
  const set = (next: FieldOption[]) => helpers.set('options', next);
  return (
    <Stack spacing={1} role="group" aria-label={t('Choices')}>
      {options.map((option, index) => (
        <Stack key={option.value || `new-${index}`} direction="row" sx={{ gap: 0.5, alignItems: 'center' }}>
          <TextField
            label={t('Choice {{number}}', { number: index + 1 })} value={option.label} fullWidth slotProps={{ htmlInput: { maxLength: 60 } }}
            onChange={(event) => set(options.map((one, at) => (at === index ? { ...one, label: event.target.value } : one)))}
          />
          <IconButton aria-label={t('Remove choice {{number}}', { number: index + 1 })} disabled={options.length <= 2} onClick={() => set(options.filter((_, at) => at !== index))}><Close fontSize="small" /></IconButton>
        </Stack>
      ))}
      {error && <Typography variant="caption" color="error" role="alert">{error}</Typography>}
      <Button color="inherit" size="small" startIcon={<Add fontSize="small" />} onClick={() => set([...options, BLANK])} sx={{ alignSelf: 'flex-start' }}>{t('Add a choice')}</Button>
    </Stack>
  );
}

function FieldRow({ field, helpers, errors }: Readonly<{ field: OwnField; helpers: RowHelpers<OwnField>; errors: Record<string, string> }>) {
  const wrong = (key: string) => errors[helpers.nameOf(key)];
  const used = field.used ? tn(field.used, 'Used by {{count}} record', 'Used by {{count}} records') : '';
  // The kind of a saved field stays, but a list may become buttons and back.
  const kinds = field.key ? KINDS.filter((kind) => kind.type === field.type) : KINDS;
  const choose = (id: string) => {
    const kind = KINDS.find((one) => one.id === id)!;
    const next = { ...field, type: kind.type, radio: !!kind.radio };
    helpers.update({ ...next, options: hasChoices(next) ? (field.options ?? [BLANK, BLANK]) : undefined });
  };
  const toggle = (key: 'list' | 'multiple' | 'hidden', label: string, on: boolean, value: (checked: boolean) => boolean) => (
    <FormControlLabel control={<Switch size="small" checked={on} onChange={(event) => helpers.set(key, value(event.target.checked))} />} label={label} />
  );
  return (
    <Stack spacing={1.5}>
      <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ gap: 1 }}>
        <TextField
          label={t('Name')} value={field.label} onChange={(event) => helpers.set('label', event.target.value)} name={helpers.nameOf('label')} fullWidth required
          error={!!wrong('label')} helperText={wrong('label') ?? used} slotProps={{ htmlInput: { maxLength: 60 } }}
        />
        <TextField select label={t('Kind')} value={kindOf(field)?.id ?? ''} onChange={(event) => choose(event.target.value)} fullWidth disabled={kinds.length < 2} error={!!wrong('type')} helperText={wrong('type')}>
          {kinds.map((kind) => <MenuItem key={kind.id} value={kind.id}>{t(kind.label)}</MenuItem>)}
        </TextField>
      </Stack>
      {hasChoices(field) && <Choices field={field} helpers={helpers} error={wrong('options')} />}
      <TextField label={t('Help text (optional)')} value={field.help ?? ''} onChange={(event) => helpers.set('help', event.target.value)} fullWidth error={!!wrong('help')} helperText={wrong('help')} slotProps={{ htmlInput: { maxLength: 200 } }} />
      <Stack direction="row" sx={{ flexWrap: 'wrap', columnGap: 2 }}>
        {toggle('hidden', t('Shown'), !field.hidden, (checked) => !checked)}
        {field.type !== 'longtext' && toggle('list', t('In the table'), !!field.list, Boolean)}
        {field.type === 'file' && toggle('multiple', t('Several files'), !!field.multiple, Boolean)}
      </Stack>
    </Stack>
  );
}

function OwnFieldsDialog({ item, onSaved, onClose }: Readonly<{ item: OwnFields; onSaved: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const [version, setVersion] = useState(item.version);
  const [rows, setRows] = useState(item.fields);
  const [errors, setErrors] = useState<Record<string, string>>({});

  const save = async () => {
    setErrors({});
    const fields = rows.map(({ used: _, ...field }) => ({ ...field, options: field.options?.map(({ value, ...option }) => (value ? { value, ...option } : option)) }));
    try {
      await request(`${orgApi(org.slug)}/own-fields/${encodeURIComponent(item.module)}`, { method: 'PUT', body: { fields, version } });
    } catch (error) {
      const latest = newerOf<OwnFields>(error);
      if (latest) {
        setVersion(latest.version);
        setRows(latest.fields);
      }
      throw error;
    }
    notifySuccess(t('Fields of {{list}} saved', { list: item.name }));
    onSaved();
  };

  return (
    <FormDialog title={t('Your fields for {{list}}', { list: item.name.toLowerCase() })} description={t('They show in the form, the table, the filters and the import of this list, for everyone in {{org}}.', { org: org.name })} onSubmit={save} onFieldErrors={setErrors} onClose={onClose}>
      <RepeatingRows<OwnField>
        label={t('Field')} rows={rows} onChange={setRows} prefix="fields" errors={errors} error={errors.fields} max={FIELDS_MAX} reorderable addLabel={t('Add a field')}
        newRow={() => ({ key: '', label: '', type: 'text' })} rowTitle={(row, index) => row.label || t('Field {{number}}', { number: index + 1 })}
        canRemove={(row) => !row.used}
        renderRow={(row, helpers) => <FieldRow field={row} helpers={helpers} errors={errors} />}
      />
    </FormDialog>
  );
}

/** The fields an organization adds to the portal's records itself, for its owners and admins. */
export function OwnFieldsCards() {
  const { org, reload: reloadSession } = usePortal();
  const { data, error, reload } = useApi<{ items: OwnFields[] }>(`${orgApi(org.slug)}/own-fields`);
  const [editing, setEditing] = useState<OwnFields | null>(null);

  const saved = () => {
    setEditing(null);
    reload();
    reloadSession?.();
  };

  return (
    <Stack spacing={1.5} sx={{ pt: 2 }}>
      <SectionHeader level={2} title={t('Your own fields')} description={t('What {{org}} wants to keep that the forms do not ask for yet.', { org: org.name })} />
      {error && <Alert severity="error" action={<Button color="inherit" onClick={reload}>{t('Retry')}</Button>}>{error.message}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={80} />}
      {data?.items.map((item) => (
        <Card
          key={item.module} title={item.name}
          action={<Button color="inherit" variant="outlined" size="small" startIcon={<Edit fontSize="small" />} onClick={() => setEditing(item)} aria-label={t('Edit the fields of {{list}}', { list: item.name })}>{t('Edit')}</Button>}
        >
          {item.fields.length === 0 && <Typography variant="body2" color="text.secondary">{t('None yet.')}</Typography>}
          <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>
            {item.fields.map((field) => (
              <Chip key={field.key} size="small" variant="outlined" label={field.hidden ? t('{{option}} (hidden)', { option: field.label }) : field.label} sx={field.hidden ? { color: 'text.disabled' } : undefined} />
            ))}
          </Stack>
        </Card>
      ))}
      {editing && <OwnFieldsDialog item={editing} onSaved={saved} onClose={() => setEditing(null)} />}
    </Stack>
  );
}
