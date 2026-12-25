import Autocomplete from '@mui/material/Autocomplete';
import CircularProgress from '@mui/material/CircularProgress';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useContext, useEffect, useState, type FocusEventHandler, type Ref } from 'react';
import { t } from '../i18n/texts.ts';
import { errorMessage, listQuery, moduleApi, request, useApi, withQuery } from '../api.ts';
import { PortalContext } from '../context.ts';
import { recordTitle } from '../fields.ts';
import { useDebounced } from '../hooks.ts';
import type { Field, PortalRecord, RecordPage, RefLink } from '../types.ts';
import { QuickAdd } from './QuickAdd.tsx';

/** `add`: no record yet, but one to make with the title that was typed. `quick`: opens the short form for a new one. */
type Option = { id: string; title: string; add?: boolean; quick?: boolean };

type Props = Readonly<{
  field: Field; value: string; onChange: (id: string) => void;
  label: string; help: string; error?: string; org?: string; link?: RefLink;
  name?: string; inputRef?: Ref<HTMLInputElement>; onBlur?: FocusEventHandler;
}>;

const PAGE = 10;

/**
 * Picks a record of the field's module. Typing searches that module through the list API (`q=`, 10 at a time);
 * the current link shows its title (from the record's `refs`). The list always ends with "Add new", which opens the
 * module's short form (`QuickAdd`); a field with `addNew` makes a typed name right away instead.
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
  const [quick, setQuick] = useState<string | null>(null);
  const q = useDebounced(text, 250);

  useEffect(() => {
    // A new value from outside (a reloaded record) replaces the choice, and so does a title that arrives later.
    const titled = link?.id === value && !!link.title;
    setSelected((current) => (!value ? null : current?.id === value && !titled ? current : known(value)));
  }, [value, link?.id, link?.title]);

  const path = open && org && target ? withQuery(moduleApi(org, target.id), listQuery({ q, page: 1, pageSize: PAGE })) : null;
  const { data, loading, error: loadError } = useApi<RecordPage>(path);
  const options: Option[] = target ? (data?.items ?? []).map((r) => ({ id: r.id, title: recordTitle(target.titleField, r, r.id) })) : [];
  const typed = q.trim();
  if (target && field.addNew && typed && !loading && !options.some((o) => o.title.toLowerCase() === typed.toLowerCase())) options.push({ id: '', title: typed, add: true });
  const noun = target?.name.toLowerCase() ?? t('records');
  const nothing = q ? t('No {{name}} match “{{search}}”', { name: noun, search: q }) : t('No {{name}} yet', { name: noun });
  // Not for a module only its portal's actions write, and not beside the instant "Add" of a typed name.
  if (target && org && target.writes !== 'extension' && !loading && !loadError && !options.some((o) => o.add)) {
    options.push({ id: 'quick', title: typed, quick: true });
  }
  const empty = options.every((o) => o.quick);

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
    <>
    <Autocomplete<Option>
      options={options} value={selected} size="small" fullWidth
      open={open} onOpen={() => setOpen(true)} onClose={() => setOpen(false)} onBlur={onBlur}
      filterOptions={(all) => all} isOptionEqualToValue={(a, b) => a.id === b.id} getOptionLabel={(option) => option.title}
      renderOption={(props, option) => (
        <li {...props} key={option.quick ? 'quick' : option.id}>
          {option.quick ? (
            <span>
              {empty && <Typography component="span" variant="body2" color="text.secondary" sx={{ display: 'block' }}>{nothing}</Typography>}
              {t('+ Add new {{record}}', { record: target!.singular.toLowerCase() })}
            </span>
          ) : option.add ? t('Add “{{name}}”', { name: option.title }) : option.title}
        </li>
      )}
      loading={loading} loadingText={t('Searching…')}
      noOptionsText={loadError ? errorMessage(loadError) : nothing}
      onInputChange={(_, next, reason) => setText(reason === 'input' ? next : '')}
      onChange={(_, next) => {
        setRefused('');
        if (next?.quick) setQuick(next.title);
        else if (next?.add) void add(next.title);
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
    {quick !== null && (
      <QuickAdd
        org={org!} module={target!} title={quick} onClose={() => setQuick(null)}
        onAdded={(made) => { setQuick(null); choose({ id: made.id, title: recordTitle(target!.titleField, made, made.id) }); }}
      />
    )}
    </>
  );
}
