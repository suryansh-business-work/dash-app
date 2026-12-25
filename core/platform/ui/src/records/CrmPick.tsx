import Autocomplete from '@mui/material/Autocomplete';
import TextField from '@mui/material/TextField';
import { useContext, useEffect, useState } from 'react';
import { PortalContext } from '../context.ts';
import type { AnyForm } from '../forms/useSchemaForm.ts';
import { useDebounced } from '../hooks.ts';
import { t } from '../i18n/texts.ts';
import { OPEN_RECORD } from '../search/OpenRecord.ts';
import { searchParams, searchPortal, type RecordHit } from '../search/searchApi.ts';
import type { Module, SessionApp } from '../types.ts';

/** The CRM modules that hold people, and the fields of a hit that fill the form. */
const PEOPLE = ['contacts', 'leads'] as const;
const FACTS = { email: 'Email: ', phone: 'Phone: ' } as const;

const fact = (hit: RecordHit, key: keyof typeof FACTS): string | undefined => hit.facts.find((line) => line.startsWith(FACTS[key]))?.slice(FACTS[key].length);

type Props = Readonly<{ module: Module; form: AnyForm }>;

/**
 * Picks a person already in the CRM for a module with a `fromCrm` link field: their name, email and phone fill the form
 * and the field keeps the address of the CRM record. The CRM is asked with the person's own sign-in, as the global
 * search asks it, so nobody sees more than in the CRM itself. Nothing is drawn without a link field or the CRM.
 */
export function CrmPick({ module, form }: Props) {
  const portal = useContext(PortalContext);
  const link = module.fields.find((field) => field.fromCrm);
  const crm = portal?.session.apps.find((app) => app.id === 'crm');
  if (!portal || !link || !crm) return null;
  return <Search module={module} form={form} link={link.key} crm={crm} org={portal.org.slug} />;
}

function Search({ module, form, link, crm, org }: Props & Readonly<{ link: string; crm: SessionApp; org: string }>) {
  const [text, setText] = useState('');
  const [found, setFound] = useState<{ query: string; hits: RecordHit[]; failed: boolean }>({ query: '', hits: [], failed: false });
  const q = useDebounced(text.trim(), 300);

  useEffect(() => {
    if (!q) return undefined;
    const controller = new AbortController();
    searchPortal(crm, false, org, searchParams(q, { limit: 10, modules: PEOPLE }), controller.signal)
      // An answer to an older search is harmless: only the one for what is typed now is shown.
      .then((answer) => setFound({ query: q, hits: answer?.records ?? [], failed: !answer }))
      .catch(() => setFound({ query: q, hits: [], failed: true }));
    return () => controller.abort();
  }, [q, crm, org]);

  const pick = (hit: RecordHit) => {
    const values: Record<string, string | undefined> = {
      [module.titleField]: hit.title,
      email: fact(hit, 'email'),
      phone: fact(hit, 'phone'),
      [link]: `${crm.url.replace(/\/+$/, '')}/o/${encodeURIComponent(org)}?${OPEN_RECORD}=${encodeURIComponent(`${hit.module}:${hit.id}`)}`,
    };
    for (const field of module.fields) {
      const value = values[field.key];
      if (value !== undefined) form.setValue(field.key, value, { shouldDirty: true, shouldValidate: true });
    }
  };

  const answered = q !== '' && found.query === q;
  const none = answered && found.failed ? t('The CRM could not be searched.') : t('Nobody in the CRM matches.');
  return (
    <Autocomplete<RecordHit>
      size="small" fullWidth options={answered ? found.hits : []} filterOptions={(all) => all} value={null} blurOnSelect
      getOptionLabel={(hit) => hit.title}
      loading={q !== '' && !answered} loadingText={t('Searching…')} noOptionsText={q ? none : t('Type a name, email or phone')}
      onInputChange={(_, next, reason) => setText(reason === 'input' ? next : '')}
      onChange={(_, hit) => pick(hit!)}
      renderOption={(props, hit) => (
        <li {...props} key={`${hit.module}:${hit.id}`}>{[hit.title, fact(hit, 'phone') ?? fact(hit, 'email'), hit.singular].filter(Boolean).join(' · ')}</li>
      )}
      renderInput={(params) => <TextField {...params} label={t('Pick from CRM')} helperText={t('Fills the details below. Or type them yourself.')} />}
    />
  );
}
