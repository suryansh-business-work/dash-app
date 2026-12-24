import Autocomplete from '@mui/material/Autocomplete';
import CircularProgress from '@mui/material/CircularProgress';
import TextField from '@mui/material/TextField';
import { useContext, useEffect, useState, type FocusEventHandler, type Ref } from 'react';
import { t } from '../i18n/texts.ts';
import { errorMessage, listQuery, moduleApi, request, useApi, withQuery } from '../api.ts';
import { PortalContext } from '../context.ts';
import { recordTitle } from '../fields.ts';
import { useDebounced } from '../hooks.ts';
import type { Field, PortalRecord, RecordPage, RefLink } from '../types.ts';

/** `add`: no record yet, but one to make with the title that was typed. */
type Option = { id: string; title: string; add?: boolean };

type Props = Readonly<{
  field: Field; value: string; onChange: (id: string) => void;
  label: string; help: string; error?: string; org?: string; link?: RefLink;
  name?: string; inputRef?: Ref<HTMLInputElement>; onBlur?: FocusEventHandler;
}>;

const PAGE = 10;

/**
 * Picks a record of the field's module. Typing searches that module through the list API (`q=`, 10 at a time);
 * the current link shows its title (from the record's `refs`). A field with `addNew` also offers to make what is missing.
 */
export function RefPicker({ field, value, onChange, label, help, error, org: orgProp, link, name, inputRef, onBlur }: Props) {
  const portal = useContext(PortalContext);
  const org = orgProp ?? portal?.org.slug;
  const target = portal?.definition.modules.find((m) => m.id === field.module);
  const known = (id: string): Option => ({ id, title: link?.id === id && link.title ? link.title : id });
  const [selected, setSelected] = useState<Option | null>(value ? known(value) : null);
  const [open, setOpen] = useState(false);
  const [text, setText] = useState('');
  const [refused, setRefused] = useState('');
  const q = useDebounced(text, 250);

  useEffect(() => {
    // A new value from outside (a reloaded record) replaces the choice.
    setSelected((current) => (!value ? null : current?.id === value ? current : known(value)));
  }, [value, link?.id, link?.title]);

  const path = open && org && target ? withQuery(moduleApi(org, target.id), listQuery({ q, page: 1, pageSize: PAGE })) : null;
  const { data, loading, error: loadError } = useApi<RecordPage>(path);
  const options: Option[] = target ? (data?.items ?? []).map((r) => ({ id: r.id, title: recordTitle(target.titleField, r, r.id) })) : [];
  const typed = q.trim();
  if (target && field.addNew && typed && !loading && !options.some((o) => o.title.toLowerCase() === typed.toLowerCase())) options.push({ id: '', title: typed, add: true });
  const noun = target?.name.toLowerCase() ?? t('records');

  const choose = (next: Option | null) => {
    setSelected(next);
    onChange(next?.id ?? '');
  };
  const add = async (title: string) => {
    try {
      const made = await request<PortalRecord>(moduleApi(org!, target!.id), { method: 'POST', body: { values: { [target!.titleField]: title } } });
      choose({ id: made.id, title });
    } catch (problem) {
      setRefused(errorMessage(problem));
    }
  };

  return (
    <Autocomplete<Option>
      options={options} value={selected} size="small" fullWidth
      open={open} onOpen={() => setOpen(true)} onClose={() => setOpen(false)} onBlur={onBlur}
      filterOptions={(all) => all} isOptionEqualToValue={(a, b) => a.id === b.id} getOptionLabel={(option) => option.title}
      renderOption={(props, option) => <li {...props} key={option.id}>{option.add ? t('Add “{{name}}”', { name: option.title }) : option.title}</li>}
      loading={loading} loadingText={t('Searching…')}
      noOptionsText={loadError ? errorMessage(loadError) : q ? t('No {{name}} match “{{search}}”', { name: noun, search: q }) : t('No {{name}} yet', { name: noun })}
      onInputChange={(_, next, reason) => setText(reason === 'input' ? next : '')}
      onChange={(_, next) => {
        setRefused('');
        if (next?.add) void add(next.title);
        else choose(next);
      }}
      renderInput={(params) => (
        <TextField
          {...params} name={name} inputRef={inputRef} label={label} required={field.required} error={!!error || !!refused} helperText={refused || help}
          slotProps={{
            ...params.slotProps,
            input: {
              ...params.slotProps.input,
              endAdornment: <>{loading && open ? <CircularProgress color="inherit" size={16} /> : null}{params.slotProps.input.endAdornment}</>,
            },
          }}
        />
      )}
    />
  );
}
