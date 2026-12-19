/**
 * Branding: the organization's name, pictures, colours for light and dark, font and contact links, with a preview of
 * how they look together. Start from a ready theme or set every colour; each one says how well it can be read. One
 * record per organization; it is created on the first save.
 */
import {
  Card, fileUrl, Form, FormSelect, FormSubmit, FormText, notifySuccess, SectionHeader, useApi, useChoices, useFormField, usePortal, useSchemaForm, type FileValue,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { brandingPath, files, jsonObject, saveSettings, str, type SettingsAnswer } from './api.ts';
import { Loading, Problem, ReadOnly, useManager } from './common.tsx';
import { contrast, READABLE } from './contrast.ts';
import { PicturesField } from './forms.tsx';
import { brandingSchema, HEX, TOKENS, type Token, type TokenSet } from './schemas.ts';

type Mode = 'light' | 'dark';
const NAMES = Object.keys(TOKENS) as Token[];
/** The app's own colours: what an empty field means, the same as the server checks against. */
export const OWN: Record<Mode, TokenSet> = {
  light: { background: '#f8fafc', surface: '#ffffff', text: '#111827', mutedText: '#4b5563', border: '#e5e7eb', success: '#15803d', warning: '#b45309', danger: '#b91c1c', info: '#1d4ed8' },
  dark: { background: '#0b0f14', surface: '#121212', text: '#f3f4f6', mutedText: '#a1a1aa', border: '#2e2e33', success: '#4ade80', warning: '#fbbf24', danger: '#f87171', info: '#60a5fa' },
};
const NONE = Object.fromEntries(NAMES.map((name) => [name, ''])) as TokenSet;

type Theme = { name: string; colours: { primaryColor: string; accentColor: string; primaryColorDark: string; accentColorDark: string }; light?: Partial<TokenSet>; dark?: Partial<TokenSet> };
/** Colours that go together and read well on both themes: a start, to change afterwards. */
export const THEMES: Theme[] = [
  { name: 'Indigo', colours: { primaryColor: '#4338CA', accentColor: '#B45309', primaryColorDark: '#A5B4FC', accentColorDark: '#FCD34D' } },
  { name: 'Forest', colours: { primaryColor: '#166534', accentColor: '#9A3412', primaryColorDark: '#86EFAC', accentColorDark: '#FDBA74' }, light: { background: '#f5f8f4' }, dark: { background: '#0c120d' } },
  { name: 'Ocean', colours: { primaryColor: '#075985', accentColor: '#0F766E', primaryColorDark: '#7DD3FC', accentColorDark: '#5EEAD4' }, light: { background: '#f3f9fc' }, dark: { background: '#0a1118' } },
  { name: 'Rose', colours: { primaryColor: '#9F1239', accentColor: '#6B21A8', primaryColorDark: '#FDA4AF', accentColorDark: '#D8B4FE' }, light: { background: '#fdf6f7' }, dark: { background: '#140b0e' } },
  { name: 'Slate', colours: { primaryColor: '#1E293B', accentColor: '#1D4ED8', primaryColorDark: '#CBD5E1', accentColorDark: '#93C5FD' } },
  { name: 'Teal', colours: { primaryColor: '#115E59', accentColor: '#A21CAF', primaryColorDark: '#5EEAD4', accentColorDark: '#F0ABFC' } },
  { name: 'Paper', colours: { primaryColor: '#292524', accentColor: '#9A3412', primaryColorDark: '#E7E5E4', accentColorDark: '#FDBA74' }, light: { background: '#faf7f0', surface: '#fffdf8', text: '#1c1917', mutedText: '#57534e', border: '#e7e2d6' }, dark: { background: '#12100e', surface: '#1c1917', text: '#f5f5f4', mutedText: '#b8b2ac', border: '#3a3531' } },
  { name: 'High contrast', colours: { primaryColor: '#000000', accentColor: '#1E3A8A', primaryColorDark: '#FFFFFF', accentColorDark: '#FDE047' }, light: { background: '#ffffff', text: '#000000', mutedText: '#262626', border: '#737373' }, dark: { background: '#000000', surface: '#000000', text: '#ffffff', mutedText: '#e5e5e5', border: '#a3a3a3' } },
];

const MODES = [{ value: 'light', label: 'Light' }, { value: 'dark', label: 'Dark' }, { value: 'system', label: 'Follow the device' }];
const IMAGES = [
  ['logo', 'Logo', 'On light pages. PNG or WebP with a clear background, 400 by 120.'],
  ['logoDark', 'Logo on dark', 'The same size, for dark pages.'],
  ['favicon', 'Favicon', 'The browser tab. Square, 64 by 64.'],
  ['loginBackground', 'Sign-in background', 'Behind the sign-in form. 1600 by 1200.'],
  ['emailLogo', 'Email logo', 'On top of emails, on white. PNG, 400 by 120.'],
  ['appIcon', 'App icon', 'Your mobile app. Square and without round corners, 1024 by 1024.'],
  ['appSplash', 'App start screen', 'While the mobile app opens. 1242 by 2688, with the logo in the middle.'],
] as const;
type ImageKey = (typeof IMAGES)[number][0];
const TEXTS = ['appName', 'tagline', 'primaryColor', 'accentColor', 'primaryColorDark', 'accentColorDark', 'colorMode', 'fontFamily', 'supportEmail', 'supportPhone', 'website', 'termsUrl', 'privacyUrl', 'emailFooter'] as const;

export function Branding({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const answer = useApi<SettingsAnswer>(brandingPath(org.slug));
  if (answer.loading && !answer.data) return <Loading />;
  if (answer.error && !answer.data) return <Problem error={answer.error} retry={answer.reload} />;
  return <BrandingForm key={answer.data?.record?.version ?? 0} title={title} answer={answer.data ?? { record: null }} />;
}

/** What a record holds, as the form does. */
function startOf(values: Record<string, unknown>, orgName: string | null) {
  const stored = jsonObject<Record<Mode, Partial<TokenSet>>>(values.tokens);
  const texts = Object.fromEntries(TEXTS.map((key) => [key, str(values[key])])) as Record<(typeof TEXTS)[number], string>;
  const images = Object.fromEntries(IMAGES.map(([key]) => [key, files(values[key])])) as Record<ImageKey, FileValue[]>;
  return {
    ...texts,
    appName: orgName ?? texts.appName,
    colorMode: texts.colorMode || 'system',
    fontFamily: texts.fontFamily || 'inter',
    tokens: { light: { ...NONE, ...stored.light }, dark: { ...NONE, ...stored.dark } },
    ...images,
  };
}

/** `#abc` as `#aabbcc`, which the browser's colour picker needs. */
const long = (hex: string) => (hex.length === 4 ? `#${[...hex.slice(1)].map((c) => c + c).join('')}` : hex);
const filledOnly = (set: TokenSet) => Object.fromEntries(Object.entries(set).filter(([, hex]) => hex));
const first = (...colours: string[]) => colours.find((c) => HEX.test(c))!;

function BrandingForm({ title, answer }: Readonly<{ title: string; answer: SettingsAnswer }>) {
  const { org } = usePortal();
  const manager = useManager();
  const fonts = useChoices('branding', 'fontFamily');
  const [record, setRecord] = useState(answer.record);
  const [warnings, setWarnings] = useState(answer.warnings ?? []);
  const [mode, setMode] = useState<Mode>('light');
  const [uploading, setUploading] = useState(false);
  const form = useSchemaForm(brandingSchema, {
    defaultValues: startOf(record?.values ?? {}, record ? null : org.name),
    onSubmit: async ({ tokens, ...values }) => {
      const images = Object.fromEntries(IMAGES.map(([key]) => [key, values[key][0] ?? null]));
      const own = { light: filledOnly(tokens.light), dark: filledOnly(tokens.dark) };
      const out = await saveSettings(brandingPath(org.slug), { ...values, ...images, tokens: JSON.stringify(own) }, record?.version ?? null);
      setRecord(out.record);
      setWarnings(out.warnings ?? []);
      form.reset(undefined, { keepValues: true });
      notifySuccess('Branding saved.');
    },
  });
  const draft = form.watch();
  const dark = mode === 'dark';
  const set = Object.fromEntries(NAMES.map((name) => [name, first(draft.tokens[mode][name], OWN[mode][name])])) as TokenSet;
  // A dark colour that is not set is the light one.
  const primary = first(dark ? draft.primaryColorDark : '', draft.primaryColor, '#1f2937');
  const accent = first(dark ? draft.accentColorDark : '', draft.accentColor, primary);
  const onColour = dark ? '#121212' : '#ffffff';
  const pick = (theme: Theme) => {
    for (const [key, hex] of Object.entries(theme.colours)) form.setValue(key as keyof Theme['colours'], hex, { shouldDirty: true });
    form.setValue('tokens', { light: { ...NONE, ...theme.light }, dark: { ...NONE, ...theme.dark } }, { shouldDirty: true });
  };
  const text = (name: (typeof TEXTS)[number], label: string, extra: object = {}) => <FormText name={name} label={label} disabled={!manager} {...extra} />;
  const pair = { direction: { xs: 'column', sm: 'row' }, spacing: 2 } as const;
  const logo = (dark && draft.logoDark[0]) || draft.logo[0];
  const modes = (
    <ToggleButtonGroup exclusive size="small" value={mode} onChange={(_, next: Mode | null) => next && setMode(next)} aria-label="Theme to edit">
      <ToggleButton value="light">Light</ToggleButton>
      <ToggleButton value="dark">Dark</ToggleButton>
    </ToggleButtonGroup>
  );

  return (
    <Form form={form} label={title}>
      <SectionHeader title={title} description="How the organization looks in every portal and in its emails. Portals keep every text readable: a colour that is too light or too dark is shifted there. Open pages show a change after a reload." actions={manager && <FormSubmit disabled={uploading}>Save branding</FormSubmit>} />
      {!manager && <ReadOnly />}
      {warnings.length > 0 && <Alert severity="warning">{warnings.map((w) => <div key={w}>{w}</div>)}</Alert>}
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={3} sx={{ alignItems: 'flex-start' }}>
        <Stack spacing={3} sx={{ flex: 1, width: '100%' }}>
          <Card title="Identity">
            <Stack spacing={2.5}>
              {text('appName', 'App name')}
              {text('tagline', 'Tagline')}
              <Stack {...pair}>
                <FormSelect name="fontFamily" label="Font" disabled={!manager} options={fonts.offered(draft.fontFamily)} />
                <FormSelect name="colorMode" label="Theme" disabled={!manager} options={MODES} />
              </Stack>
            </Stack>
          </Card>
          {manager && (
            <Card title="Ready themes">
              <Box sx={{ display: 'grid', gap: 1, gridTemplateColumns: 'repeat(auto-fill, minmax(150px, 1fr))' }} role="group" aria-label="Ready themes">
                {THEMES.map((theme) => (
                  <Button key={theme.name} variant="outlined" color="inherit" onClick={() => pick(theme)} sx={{ minHeight: 48, justifyContent: 'flex-start' }} startIcon={<Dots theme={theme} />}>{theme.name}</Button>
                ))}
              </Box>
            </Card>
          )}
          <Card title="Colours" action={modes}>
            <Stack spacing={2.5}>
              {dark ? (
                <>
                  <ColourField name="primaryColorDark" label="Main colour, dark mode" own={first(draft.primaryColor, '#1f2937')} against={set.surface} disabled={!manager} hint="Left empty: the light one." />
                  <ColourField name="accentColorDark" label="Accent colour, dark mode" own={accent} against={set.surface} disabled={!manager} hint="Left empty: the light one." />
                </>
              ) : (
                <>
                  <ColourField name="primaryColor" label="Main colour" own="#1f2937" against="#ffffff" disabled={!manager} hint="Buttons, with white text on them." />
                  <ColourField name="accentColor" label="Accent colour" own={primary} against="#ffffff" disabled={!manager} hint="Highlights, with white text on them." />
                </>
              )}
              {NAMES.map((name) => (
                <ColourField
                  key={`${mode}.${name}`}
                  name={`tokens.${mode}.${name}`}
                  label={TOKENS[name][0]}
                  hint={TOKENS[name][1]}
                  own={OWN[mode][name]}
                  against={['background', 'surface'].includes(name) ? set.text : name === 'border' ? null : set.surface}
                  disabled={!manager}
                />
              ))}
              {manager && <Button color="inherit" sx={{ alignSelf: 'flex-start' }} onClick={() => form.setValue(`tokens.${mode}`, NONE, { shouldDirty: true })}>{`Use the app's own ${mode} colours`}</Button>}
            </Stack>
          </Card>
          <Card title="Pictures">
            <Stack spacing={2.5}>
              {IMAGES.map(([name, label, guide]) => (
                <Box key={name}>
                  <PicturesField name={name} label={label} module="branding" disabled={!manager} onBusy={setUploading} />
                  <Typography variant="caption" color="text.secondary">{guide}</Typography>
                </Box>
              ))}
            </Stack>
          </Card>
          <Card title="Contact and links">
            <Stack spacing={2.5}>
              {text('supportEmail', 'Support email')}
              {text('supportPhone', 'Support phone')}
              {text('website', 'Website')}
              {text('termsUrl', 'Terms of service')}
              {text('privacyUrl', 'Privacy policy')}
              {text('emailFooter', 'Email footer', { multiline: true, minRows: 2 })}
            </Stack>
          </Card>
        </Stack>
        <Box sx={{ width: { xs: '100%', md: 340 }, position: { md: 'sticky' }, top: { md: 16 } }}>
          <Card title="Preview">
            <Box
              aria-label="Preview"
              role="figure"
              sx={{ borderRadius: 2, overflow: 'hidden', border: 1, borderColor: set.border, bgcolor: set.background, color: set.text, fontFamily: draft.fontFamily === 'system' ? 'system-ui' : fonts.label(draft.fontFamily) }}
            >
              <Box sx={{ bgcolor: primary, color: onColour, p: 2 }}>
                {logo && <img src={fileUrl(org.slug, logo.id)} alt="" height={28} style={{ display: 'block', marginBottom: 8 }} />}
                <Typography sx={{ fontFamily: 'inherit', fontWeight: 700 }}>{draft.appName || 'App name'}</Typography>
                {draft.tagline && <Typography variant="caption" sx={{ fontFamily: 'inherit', color: 'inherit' }}>{draft.tagline}</Typography>}
              </Box>
              <Box sx={{ p: 2 }}>
                <Box sx={{ bgcolor: set.surface, border: 1, borderColor: set.border, borderRadius: 2, p: 2 }}>
                  <Typography variant="body2" sx={{ fontFamily: 'inherit', fontWeight: 600 }}>Invoice 1042</Typography>
                  <Typography variant="caption" component="p" sx={{ fontFamily: 'inherit', color: set.mutedText, mb: 1 }}>Due in three days</Typography>
                  <Stack direction="row" useFlexGap spacing={1.5} sx={{ flexWrap: 'wrap', mb: 1.5 }}>
                    {(['success', 'warning', 'danger', 'info'] as const).map((name) => <Typography key={name} variant="caption" sx={{ fontFamily: 'inherit', fontWeight: 600, color: set[name] }}>{TOKENS[name][0]}</Typography>)}
                  </Stack>
                  <Box component="span" sx={{ display: 'inline-block', px: 1.5, py: 0.5, borderRadius: 1, bgcolor: accent, color: onColour, fontSize: 13 }}>Get started</Box>
                </Box>
                {draft.emailFooter && <Typography variant="caption" component="p" sx={{ mt: 2, fontFamily: 'inherit', color: set.mutedText }}>{draft.emailFooter}</Typography>}
              </Box>
            </Box>
          </Card>
        </Box>
      </Stack>
    </Form>
  );
}

function Dots({ theme: { colours } }: Readonly<{ theme: Theme }>) {
  return <Box component="span" sx={{ width: 14, height: 14, borderRadius: '50%', bgcolor: colours.primaryColor, border: 3, borderColor: colours.accentColor, boxSizing: 'content-box' }} />;
}

/** A colour: a swatch to pick it, its code, and how well it reads `against` another one. Empty: `own`. */
function ColourField({ name, label, hint, own, against, disabled }: Readonly<{ name: string; label: string; hint: string; own: string; against: string | null; disabled: boolean }>) {
  const { value, error, onChange, onBlur, inputRef } = useFormField<string>(name);
  const shown = first(value, own);
  const ratio = against && contrast(shown, against);
  const reads = ratio && (ratio >= READABLE ? `Reads well, ${ratio.toFixed(1)} to 1.` : `Hard to read, ${ratio.toFixed(1)} to 1. Needs ${READABLE}.`);
  return (
    <Stack direction="row" spacing={1.5} sx={{ alignItems: 'flex-start' }}>
      <Box
        component="input"
        type="color"
        aria-label={`Pick: ${label}`}
        value={long(shown)}
        disabled={disabled}
        onChange={(e) => onChange((e.target as HTMLInputElement).value)}
        sx={{ width: 44, height: 44, p: 0.25, border: 1, borderColor: 'divider', borderRadius: 1, bgcolor: 'background.paper', cursor: 'pointer', flexShrink: 0 }}
      />
      <TextField
        name={name} label={label} value={value} placeholder={own} disabled={disabled} fullWidth inputRef={inputRef} onBlur={onBlur} onChange={(e) => onChange(e.target.value)}
        error={Boolean(error)} helperText={error ?? <>{hint}{reads && <Box component="span" sx={{ color: ratio < READABLE ? 'warning.main' : undefined, fontWeight: ratio < READABLE ? 600 : undefined }}> {reads}</Box>}</>}
      />
    </Stack>
  );
}
