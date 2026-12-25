import Edit from '@mui/icons-material/EditOutlined';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import FormControlLabel from '@mui/material/FormControlLabel';
import Skeleton from '@mui/material/Skeleton';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { t, tn } from '../i18n/texts.ts';
import { newerOf, orgApi, request, useApi } from '../api.ts';
import { usePortal } from '../context.ts';
import { notifySuccess } from '../feedback/notify.tsx';
import { formatRelative } from '../format.ts';
import { RepeatingRows } from '../forms/RepeatingRows.tsx';
import { Card } from '../kit/display.tsx';
import { FormDialog } from '../kit/FormDialog.tsx';
import type { OrgList, OrgListOption } from '../types.ts';
import { OwnFieldsCards } from './OwnFields.tsx';
import { SectionHeader } from './SectionHeader.tsx';

const OPTIONS_MAX = 100;

/** "12 records", or nothing when no record uses the option. */
const usedBy = (option: OrgListOption) => (option.used > 0 ? tn(option.used, 'Used by {{count}} record', 'Used by {{count}} records') : '');

function ListDialog({ list, onSaved, onClose }: Readonly<{ list: OrgList; onSaved: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const [current, setCurrent] = useState(list);
  const [rows, setRows] = useState(list.options);
  const [errors, setErrors] = useState<Record<string, string>>({});

  const save = async () => {
    setErrors({});
    const options = rows.map((row) => ({ ...(row.value ? { value: row.value } : {}), label: row.label, hidden: row.hidden }));
    try {
      await request<OrgList>(`${orgApi(org.slug)}/lists/${encodeURIComponent(list.id)}`, { method: 'PUT', body: { options, version: current.version } });
    } catch (error) {
      // Someone else saved it meanwhile: show theirs, so that saving again does not undo it unseen.
      const latest = newerOf<OrgList>(error);
      if (latest) {
        setCurrent(latest);
        setRows(latest.options);
      }
      throw error;
    }
    notifySuccess(t('{{list}} saved', { list: list.name }));
    onSaved();
  };

  return (
    <FormDialog title={t('Edit {{list}}', { list: list.name.toLowerCase() })} description={list.description} onSubmit={save} onFieldErrors={setErrors} onClose={onClose}>
      <Alert severity="info">{t('Records keep an option you hide, but forms no longer offer it. Options that came with the portal can be renamed or hidden, not removed.')}</Alert>
      <RepeatingRows<OrgListOption>
        label={t('Option')} rows={rows} onChange={setRows} prefix="options" errors={errors} error={errors.options} max={OPTIONS_MAX} reorderable addLabel={t('Add an option')}
        newRow={() => ({ value: '', label: '', hidden: false, builtIn: false, used: 0 })} rowTitle={(row, index) => row.label || t('Option {{number}}', { number: index + 1 })}
        canRemove={(row) => !row.builtIn && row.used === 0}
        renderRow={(row, helpers) => (
          <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ gap: 1, alignItems: { sm: 'center' } }}>
            <TextField
              label={t('Name')} value={row.label} onChange={(event) => helpers.set('label', event.target.value)} name={helpers.nameOf('label')} fullWidth required
              error={!!errors[`options.${helpers.index}`]} helperText={errors[`options.${helpers.index}`] ?? usedBy(row)} slotProps={{ htmlInput: { maxLength: 60 } }}
            />
            <FormControlLabel control={<Switch size="small" checked={!row.hidden} onChange={(event) => helpers.set('hidden', !event.target.checked)} />} label={t('Shown')} />
          </Stack>
        )}
      />
    </FormDialog>
  );
}

/** The portal's lists an organization makes its own (lead types, expense categories, …), for its owners and admins. */
export function ListsSection({ title }: Readonly<{ title: string }>) {
  const { org, definition, reload: reloadSession } = usePortal();
  const { data, error, reload } = useApi<{ items: OrgList[] }>(`${orgApi(org.slug)}/lists`);
  const [editing, setEditing] = useState<OrgList | null>(null);

  const saved = () => {
    setEditing(null);
    reload();
    reloadSession?.();
  };

  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description={t('The choices {{org}} uses in its forms, filters and reports. Other portals with the same list follow along.', { org: org.name })} />
      {error && <Alert severity="error" action={<Button color="inherit" onClick={reload}>{t('Retry')}</Button>}>{error.message}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={160} />}
      {data?.items.map((list) => (
        <Card
          key={list.id} title={list.name}
          action={<Button color="inherit" variant="outlined" size="small" startIcon={<Edit fontSize="small" />} onClick={() => setEditing(list)} aria-label={t('Edit {{list}}', { list: list.name })}>{t('Edit')}</Button>}
        >
          <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>
            {list.description} {t('Used in {{places}}.', { places: list.fields.map((use) => `${t(use.module)}: ${t(use.field)}`).join(', ') })}
          </Typography>
          <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>
            {list.options.map((option) => (
              <Chip key={option.value} size="small" variant="outlined" label={option.hidden ? t('{{option}} (hidden)', { option: option.label }) : option.label} sx={option.hidden ? { color: 'text.disabled' } : undefined} />
            ))}
          </Stack>
          {list.updatedAt && <Typography variant="caption" color="text.secondary" sx={{ display: 'block', mt: 1 }}>{t('Changed {{time}} by {{person}}', { time: formatRelative(list.updatedAt), person: String(list.updatedBy) })}</Typography>}
        </Card>
      ))}
      {definition.modules.some((module) => module.ownFields) && <OwnFieldsCards />}
      {editing && <ListDialog list={editing} onSaved={saved} onClose={() => setEditing(null)} />}
    </Stack>
  );
}
