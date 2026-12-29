/**
 * What may be uploaded, per place: the portals, the mobile app, the website and upload links. This portal holds its own
 * uploads to them; every save is an event, so the other portals and apps can follow the same rules.
 */
import {
  Card, FormCheckboxes, FormDialog, FormField, FormNumber, FormScope, FormSelect, FormSwitch, notifySuccess, Problem, request, rules as checks, SectionHeader, SliderField, UrlTabs, useApi,
  usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { KINDS, libraryApi, useLibrary, type RulesView, type SurfaceRules } from './api.ts';

const HINTS: Record<string, string> = {
  portals: 'For people who are signed in, here and in the portals that follow these rules.',
  mobile: 'For the mobile app. This portal only keeps and announces them.',
  website: 'For people outside: the upload links here, and the website if it follows these rules.',
};
const COPIED = ['title', 'surface', 'storageLimitMb', 'trashDays', 'keepVersions', 'driveCopies'];

/** The options a field of the rules has in the portal's definition. */
function useOptions(key: string) {
  const { definition } = usePortal();
  return definition.modules.find((m) => m.id === 'upload-rules')!.fields.find((f) => f.key === key)!.options!;
}

const between = (low: number, high: number, unit: string) => checks.whole(low, high, `Enter a whole number from ${low} to ${high}${unit}.`);
const schemaOf = (surface: string, ceilings: RulesView['ceilings']) => y.object({
  ...Object.fromEntries(KINDS.flatMap((k) => [[`${k.value}MaxMb`, between(1, ceilings[k.value]!, ' MB')], [`${k.value}Formats`, y.array()]])),
  imageFormats: y.array().test('some', 'Allow at least one format.', (_, { parent }) => KINDS.some((k) => parent[`${k.value}Formats`].length > 0)),
  compressImages: y.boolean(),
  imageQuality: y.number(),
  shrinkTo: between(320, 8192, ' pixels'),
  maxSide: between(320, 20_000, ' pixels'),
  convertTo: y.string(),
  ...(surface === 'portals' && { keepVersions: between(0, 20, ''), trashDays: between(1, 365, ' days'), storageLimitMb: between(0, 1_000_000, ' MB'), driveCopies: y.boolean() }),
});

function Formats({ kind, label, disabled }: Readonly<{ kind: string; label: string; disabled: boolean }>) {
  return <FormCheckboxes name={`${kind}Formats`} label={`${label} formats`} options={useOptions(`${kind}Formats`)} disabled={disabled} />;
}

function SurfaceForm({ rules, view, onSaved }: Readonly<{ rules: SurfaceRules; view: RulesView; onSaved: () => void }>) {
  const { org, admin } = useLibrary();
  const [saving, setSaving] = useState(false);
  const form = useSchemaForm(schemaOf(rules.surface, view.ceilings), {
    defaultValues: { ...Object.fromEntries(KINDS.map((k) => [`${k.value}Formats`, []])), ...rules.values } as Record<string, unknown>,
    onSubmit: async (values) => {
      await request(libraryApi(org, `/rules/${rules.surface}`), { method: 'PUT', body: { values: { ...rules.values, ...values }, version: rules.version || undefined } });
      notifySuccess('Upload rules saved.');
      setSaving(false);
      onSaved();
    },
  });
  const shapes = useOptions('convertTo');
  const others = view.surfaces.filter((s) => s.surface !== rules.surface);
  const number = (key: string, label: string, hint?: string) => <FormNumber name={key} size="small" label={label} hint={hint} disabled={!admin} sx={{ width: 240 }} />;
  return (
    <FormScope value={form}>
      <Stack spacing={2} component="section" aria-label={`Rules for ${rules.label}`}>
        <Typography variant="body2" color="text.secondary">{HINTS[rules.surface]}</Typography>
        <Card title="Sizes and formats">
          <Stack spacing={1.5}>
            {KINDS.map((k) => (
              <Stack key={k.value} direction={{ xs: 'column', md: 'row' }} spacing={2} sx={{ alignItems: 'flex-start' }}>
                {number(`${k.value}MaxMb`, `${k.many}: largest file (MB)`, `At most ${view.ceilings[k.value]} MB. No formats ticked means none are taken.`)}
                <Formats kind={k.value} label={k.many} disabled={!admin} />
              </Stack>
            ))}
          </Stack>
        </Card>
        <Card title="Pictures">
          <Stack spacing={1.5}>
            <FormSwitch name="compressImages" label="Make pictures smaller before they are sent" disabled={!admin} />
            <Box sx={{ maxWidth: 360 }}>
              <FormField<number> name="imageQuality">
                {({ value, onChange }) => <SliderField label="Picture quality" value={value} min={10} max={100} unit="%" hint="80% looks the same to most people and is much smaller." onChange={onChange} disabled={!admin} />}
              </FormField>
            </Box>
            <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 2 }}>
              {number('shrinkTo', 'Shrink to (pixels)', 'The longest side.')}
              {number('maxSide', 'Largest side taken (pixels)', 'A larger picture is refused.')}
              <FormSelect name="convertTo" size="small" label="Save pictures as" options={shapes} disabled={!admin} fullWidth={false} sx={{ minWidth: 220 }} />
            </Stack>
          </Stack>
        </Card>
        {rules.surface === 'portals' && (
          <Card title="The library">
            <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 2 }}>
              {number('keepVersions', 'Older versions kept', 'Per file, 0 to 20.')}
              {number('trashDays', 'Days in the trash', 'Then a file is deleted for good.')}
              {number('storageLimitMb', 'Space for the library (MB)', '0 means no limit.')}
            </Stack>
            <Typography variant="body2" color="text.secondary" sx={{ mt: 2 }}>Files are kept on DashApp's own server. A copy can go to your Google Drive too: connect it in Integrations first.</Typography>
            <FormSwitch name="driveCopies" label="Keep a copy of every file in Google Drive" disabled={!admin} />
            <Typography variant="body2" color="text.secondary">Files that are here already are copied as well, a few at a time. Private files are not. What you delete here stays in the Drive.</Typography>
          </Card>
        )}
        {admin
          ? (
            <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
              <Button variant="contained" onClick={() => void form.trigger(undefined, { shouldFocus: true }).then(setSaving)}>Save rules</Button>
              {others.map((o) => <Button key={o.surface} color="inherit" onClick={() => form.reset({ ...o.values, ...Object.fromEntries(COPIED.map((k) => [k, form.getValues(k)])) }, { keepDefaultValues: true })}>Copy from {o.label}</Button>)}
            </Stack>
          )
          : <Alert severity="info">Only admins change the rules.</Alert>}
      </Stack>
      {saving && (
        <FormDialog
          title={`Save the rules for ${rules.label}?`}
          description="New uploads follow them at once. Files that are already here stay as they are."
          submitLabel="Save rules"
          maxWidth="xs"
          danger
          onClose={() => setSaving(false)}
          form={form}
        >
          {null}
        </FormDialog>
      )}
    </FormScope>
  );
}

export function Rules({ title }: Readonly<{ title: string }>) {
  const { org } = useLibrary();
  const rules = useApi<RulesView>(libraryApi(org, '/rules'));
  const view = rules.data;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Which files may be uploaded, how large they may be, and how pictures are made smaller." />
      {rules.error && <Problem error={rules.error} retry={rules.reload} />}
      {view && (
        <UrlTabs
          label="Where people upload"
          param="for"
          items={view.surfaces.map((s) => ({ value: s.surface, label: s.label, content: <SurfaceForm key={`${s.surface}-${s.version}`} rules={s} view={view} onSaved={rules.reload} /> }))}
        />
      )}
    </Stack>
  );
}
