import { Alert, Button, Card, CardContent, Skeleton, Stack, TextField, Typography } from '@mui/material';
import { useMemo, useState, type ReactNode } from 'react';
import { useParams } from 'react-router-dom';
import type { OrgProfileView } from '../../server/platform/orgProfile.ts';
import { COUNTRIES, CURRENCIES, LANGUAGES, SIZES, type OrgProfile, type TaxSystem } from '../../server/platform/orgProfileRules.ts';
import { api, useApi } from '../api.ts';
import { BackLink } from '../components/account/BackLink.tsx';
import { ChoiceField, type Choice } from '../components/account/ChoiceField.tsx';
import { useAccountForm } from '../components/account/useAccountForm.ts';
import { FormError } from '../components/login/fields.tsx';
import { CardGrid, Page } from '../components/Page.tsx';
import { orgProfileForm } from '../forms/orgProfile.ts';

const NOT_SET: Choice = { value: '', label: 'Not set' };
const TAX: Record<TaxSystem, string> = { none: 'None', vat: 'VAT', gst: 'GST (India)' };

function named(codes: readonly string[], type: 'region' | 'currency' | 'language'): Choice[] {
  const names = new Intl.DisplayNames(navigator.language, { type });
  const list = codes.map((value) => ({ value, label: type === 'currency' ? `${value} · ${names.of(value) ?? value}` : names.of(value) ?? value }));
  return [NOT_SET, ...list.sort((a, b) => a.label.localeCompare(b.label))];
}

const months = (): Choice[] => Array.from({ length: 12 }, (_, i) => ({ value: i + 1, label: new Intl.DateTimeFormat(navigator.language, { month: 'long', timeZone: 'UTC' }).format(new Date(Date.UTC(2026, i, 1))) }));

/** What an organization is in law, its tax, its address and its habits. For its owners and admins, and super-admins. */
export function OrgProfilePage({ back }: Readonly<{ back: string }>) {
  const { slug = '' } = useParams();
  const path = `/platform/orgs/${encodeURIComponent(slug)}/profile`;
  const { data, error, reload, setData } = useApi<OrgProfileView>(path);
  const [saved, setSaved] = useState(false);
  return (
    <Page title="Organization details" back={<BackLink to={`${back}/${slug}`}>{data?.org.name ?? 'Back'}</BackLink>} description="Kept once here and told to every portal of the organization. Its owners and admins can change it.">
      {error && <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={480} />}
      {saved && <Alert severity="success" role="status">The details were saved.</Alert>}
      {data && <ProfileForm key={data.version} view={data} path={path} onSaved={(view) => { setData(view); setSaved(true); }} onTyped={() => setSaved(false)} />}
    </Page>
  );
}

function Section({ title, children }: Readonly<{ title: string; children: ReactNode }>) {
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3" sx={{ mb: 2 }}>{title}</Typography>
        <Stack spacing={2.5}>{children}</Stack>
      </CardContent>
    </Card>
  );
}

type FormProps = Readonly<{ view: OrgProfileView; path: string; onSaved: (view: OrgProfileView) => void; onTyped: () => void }>;

function ProfileForm({ view, path, onSaved, onTyped }: FormProps) {
  const form = useAccountForm<OrgProfile & { version: number }>(orgProfileForm, { ...view.profile, version: view.version }, async (values) => onSaved(await api<OrgProfileView>(path, { method: 'PUT', body: values })));
  const { field } = form;
  const system = form.form.watch('taxSystem');
  const countries = useMemo(() => named(COUNTRIES, 'region'), []);
  const currencies = useMemo(() => named(CURRENCIES, 'currency'), []);
  const languages = useMemo(() => named(LANGUAGES, 'language'), []);
  // A zone that was saved by another browser may be one this one does not list.
  const zones = useMemo(() => [...new Set([view.profile.timeZone, 'UTC', ...Intl.supportedValuesOf('timeZone')])].filter(Boolean).map((value) => ({ value, label: value.replaceAll('_', ' ') })), [view.profile.timeZone]);
  return (
    <form onSubmit={form.onSubmit} onChange={onTyped} noValidate>
      <Stack spacing={{ xs: 2.5, md: 3 }}>
        <CardGrid sx={{ alignItems: 'start' }}>
          <Section title="In law">
            <TextField label="Legal name" autoComplete="organization" {...field('legalName', 'As it stands in the register, for invoices')} />
            <TextField label="Registration number" {...field('registrationNumber')} />
            <TextField label="Address" autoComplete="address-line1" {...field('addressLine1')} />
            <TextField label="Address, second line" autoComplete="address-line2" {...field('addressLine2')} />
            <TextField label="City" autoComplete="address-level2" {...field('city')} />
            <TextField label="State or region" autoComplete="address-level1" {...field('region')} />
            <TextField label="Postal code" autoComplete="postal-code" {...field('postalCode')} />
            <ChoiceField label="Country" choices={countries} {...field('country')} />
          </Section>
          <Stack spacing={{ xs: 2.5, md: 3 }}>
            <Section title="Tax">
              <ChoiceField label="Tax system" choices={(Object.keys(TAX) as TaxSystem[]).map((value) => ({ value, label: TAX[value] }))} {...field('taxSystem')} />
              {system !== 'none' && <TextField label={system === 'gst' ? 'GSTIN' : 'VAT number'} {...field('taxNumber')} slotProps={{ htmlInput: { autoCapitalize: 'characters', spellCheck: false } }} />}
            </Section>
            <Section title="Habits">
              <ChoiceField label="Currency" choices={currencies} {...field('currency')} />
              <ChoiceField label="Language" choices={languages} {...field('language')} />
              <ChoiceField label="Time zone" choices={[NOT_SET, ...zones]} {...field('timeZone')} />
              <ChoiceField label="Its year starts in" choices={months()} {...field('fiscalYearStart')} {...form.form.register('fiscalYearStart', { valueAsNumber: true })} />
              <TextField label="Industry" {...field('industry')} />
              <ChoiceField label="People" choices={SIZES.map((value) => ({ value, label: value || 'Not set' }))} {...field('size')} />
            </Section>
          </Stack>
        </CardGrid>
        <FormError>{form.problem}</FormError>
        <Stack direction="row"><Button type="submit" variant="contained" disabled={form.busy || !form.form.formState.isDirty}>{form.busy ? 'Saving…' : 'Save details'}</Button></Stack>
      </Stack>
    </form>
  );
}
