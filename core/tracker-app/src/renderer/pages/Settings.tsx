import { Box, Button, FormControlLabel, FormHelperText, Stack, Switch, TextField, ToggleButton, ToggleButtonGroup, Typography } from '@mui/material';
import { useId, useState } from 'react';
import type { Settings as Rules } from '../../shared/api.ts';
import type { Prefs, ThemeChoice } from '../../shared/state.ts';
import { t } from '../../shared/texts.ts';
import { OPACITIES } from '../../shared/commands.ts';
import { useAction, useApp, useCall } from '../bridge.tsx';
import { momentOf } from '../format.ts';
import { ConfirmDialog } from '../kit/ConfirmDialog.tsx';
import { ErrorLine, Page, Section } from '../kit/layout.tsx';
import { PermissionList } from './Permissions.tsx';
import { UpdateLine } from './UpdateLine.tsx';

/** What the person decides on this computer, what the organization set, and the ways out. */
export function Settings() {
  const { settings, permissions } = useApp();
  return (
    <Page title={t('nav.settings')}>
      <Look />
      <Computer />
      <Section title={t('settings.updates')}><Updates /></Section>
      <Section title={t('settings.rules')}><RuleList rules={settings!} /></Section>
      {permissions.length > 0 && <Section title={t('settings.permissions')}><PermissionList /></Section>}
      <Account />
      <Section title={t('settings.about')} text={t('settings.aboutText')}><About /></Section>
    </Page>
  );
}

/** Saves a choice at once. */
function usePrefs() {
  const call = useCall();
  const { error, run } = useAction();
  return { error, save: (change: Partial<Omit<Prefs, 'login'>>) => void run(() => call('prefs.set', change)) };
}

function Look() {
  const { prefs: { theme, sound, progress, opacity }, platform } = useApp();
  const { error, save } = usePrefs();
  return (
    <Section title={t('settings.look')}>
      <Stack spacing={2}>
        <Pick label={t('settings.theme')} value={theme} choices={(['light', 'dark', 'system'] as const satisfies ThemeChoice[]).map((value) => ({ value, label: t(`settings.theme.${value}`) }))} onChange={(next) => save({ theme: next })} />
        <Pick label={t('settings.progress')} value={progress} choices={(['bar', 'ring'] as const).map((value) => ({ value, label: t(`settings.progress.${value}`) }))} onChange={(next) => save({ progress: next })} />
        {platform !== 'linux' && (
          <TextField
            select label={t('settings.opacity')} helperText={t('settings.opacityHint')} value={opacity} sx={{ maxWidth: 420 }} slotProps={{ select: { native: true } }}
            onChange={(event) => save({ opacity: Number(event.target.value) as Prefs['opacity'] })}
          >
            {OPACITIES.map((value) => <option key={value} value={value}>{value === 100 ? t('settings.opacity.solid') : t('settings.opacity.part', { value })}</option>)}
          </TextField>
        )}
        <Choice label={t('settings.sound')} hint={t('settings.soundHint')} on={sound} onChange={(next) => save({ sound: next })} />
        <ErrorLine text={error} />
      </Stack>
    </Section>
  );
}

/** One of a few, side by side. */
function Pick<T extends string>({ label, value, choices, onChange }: Readonly<{ label: string; value: T; choices: readonly { value: T; label: string }[]; onChange: (value: T) => void }>) {
  const id = useId();
  return (
    <Box>
      <Typography id={id} variant="body2" sx={{ color: 'text.secondary', mb: 0.75 }}>{label}</Typography>
      <ToggleButtonGroup exclusive value={value} aria-labelledby={id} sx={{ flexWrap: 'wrap' }} onChange={(_, next: T | null) => next && onChange(next)}>
        {choices.map((choice) => <ToggleButton key={choice.value} value={choice.value}>{choice.label}</ToggleButton>)}
      </ToggleButtonGroup>
    </Box>
  );
}

/** A switch with a sentence about what it does. */
function Choice({ label, hint, on, onChange }: Readonly<{ label: string; hint: string; on: boolean; onChange: (on: boolean) => void }>) {
  const id = useId();
  return (
    <Box>
      <FormControlLabel control={<Switch checked={on} onChange={(_, next) => onChange(next)} slotProps={{ input: { role: 'switch', 'aria-describedby': id } }} />} label={label} sx={{ minHeight: 44 }} />
      <FormHelperText id={id}>{hint}</FormHelperText>
    </Box>
  );
}

function Computer() {
  const { prefs: { openAtLogin, background }, account } = useApp();
  const call = useCall();
  const { busy, error, run } = useAction();
  const own = new Intl.DateTimeFormat().resolvedOptions().timeZone;
  const zone = account!.person.timeZone;
  const names = [...new Set([zone, ...Intl.supportedValuesOf('timeZone')])].toSorted();
  return (
    <Section title={t('settings.computer')}>
      <Stack spacing={2.5}>
        <Choice label={t('settings.start')} hint={t('settings.startHint')} on={openAtLogin} onChange={(next) => void run(() => call('prefs.set', { openAtLogin: next }))} />
        <Choice label={t('settings.background')} hint={t('settings.backgroundHint')} on={background} onChange={(next) => void run(() => call('prefs.set', { background: next }))} />
        <TextField
          select label={t('settings.zone')} helperText={t('settings.zoneHint')} value={zone} disabled={busy} sx={{ maxWidth: 420 }}
          slotProps={{ select: { native: true }, inputLabel: { shrink: true } }} onChange={(event) => void run(() => call('timeZone.set', { timeZone: event.target.value }))}
        >
          <option value="">{t('settings.zoneComputer', { zone: own })}</option>
          {names.map((name) => <option key={name} value={name}>{name}</option>)}
        </TextField>
        <ErrorLine text={error} />
      </Stack>
    </Section>
  );
}

function Updates() {
  const { version, prefs: { autoUpdate }, update: { status, checkedAt, notes } } = useApp();
  const call = useCall();
  const { error, run } = useAction();
  const lines = [t('settings.version', { version }), checkedAt !== null && t('settings.checkedAt', { time: momentOf(checkedAt) }), status === 'none' && checkedAt !== null && t('update.current')];
  return (
    <Stack spacing={2}>
      <Box>{lines.filter((line) => line !== false).map((line) => <Typography key={line}>{line}</Typography>)}</Box>
      <UpdateLine />
      {notes && status !== 'none' && (
        <Box>
          <Typography variant="h3">{t('update.notes')}</Typography>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-line' }}>{notes}</Typography>
        </Box>
      )}
      <Choice label={t('settings.autoUpdate')} hint={t('settings.autoUpdateHint')} on={autoUpdate} onChange={(next) => void run(() => call('prefs.set', { autoUpdate: next }))} />
      <ErrorLine text={error} />
      <Box><Button loading={status === 'checking'} onClick={() => void run(() => call('update.check'))}>{t('settings.check')}</Button></Box>
    </Stack>
  );
}

function RuleList({ rules: { intervalMinutes, screenshots: { perInterval, maxWidth, blur }, windowTitles, webcam, location } }: Readonly<{ rules: Rules }>) {
  const shots = perInterval > 0;
  const lines = [
    t('settings.rule.interval', { minutes: intervalMinutes }),
    shots ? t('settings.rule.shots', { count: perInterval, width: maxWidth }) : t('settings.rule.noShots'),
    shots && blur && t('settings.rule.blur'),
    t(windowTitles ? 'settings.rule.titles' : 'settings.rule.noTitles'),
    shots && webcam.enabled && t('settings.rule.webcam'),
    location.enabled && t('settings.rule.location'),
  ].filter((line) => line !== false);
  return <Box component="ul" sx={{ m: 0, pl: 2.5, display: 'grid', gap: 1 }}>{lines.map((line) => <Typography component="li" key={line}>{line}</Typography>)}</Box>;
}

function Account() {
  const { account, consent } = useApp();
  const call = useCall();
  const [asked, setAsked] = useState<'withdraw' | 'signOut' | null>(null);
  const { person, org } = account!;
  const close = () => setAsked(null);
  return (
    <Section title={t('settings.account')} text={t('settings.signedInAs', { name: person.name || person.email, org: org.name })}>
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1.5 }}>
        {consent && <Button color="error" onClick={() => setAsked('withdraw')}>{t('settings.withdraw')}</Button>}
        <Button onClick={() => setAsked('signOut')}>{t('settings.signOut')}</Button>
      </Stack>
      {asked === 'withdraw' && (
        <ConfirmDialog
          title={t('settings.withdrawAsk')} text={t('settings.withdrawText')} action={t('settings.withdraw')} onClose={close}
          onConfirm={() => call('consent.answer', { version: consent!.version, answer: 'withdraw', name: '' })}
        />
      )}
      {asked === 'signOut' && <ConfirmDialog title={t('settings.signOutAsk')} text={t('settings.signOutText')} action={t('settings.signOut')} onClose={close} onConfirm={() => call('signOut')} />}
    </Section>
  );
}

function About() {
  const call = useCall();
  const { error, run } = useAction();
  return (
    <Stack spacing={1.5}>
      <ErrorLine text={error} />
      <Box><Button onClick={() => void run(() => call('open', { what: 'portal' }))}>{t('settings.portal')}</Button></Box>
    </Stack>
  );
}
