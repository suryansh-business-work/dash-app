/** The app for this computer: the file that fits, how to install it and what it may ask for. The same on a public page, for people before their first sign-in. */
import { Card, Empty, fileSize, KeyValues, sectionPath, t, useApi, usePortal } from '@dashapp/platform-ui';
import CheckCircle from '@mui/icons-material/CheckCircleOutlined';
import Download from '@mui/icons-material/Download';
import RadioButtonUnchecked from '@mui/icons-material/RadioButtonUnchecked';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { Link as To } from 'react-router-dom';
import type { Me, Platform, Release, ReleaseFile } from './api.ts';
import { Frame, Loaded, moment } from './common.tsx';
import { ARCH, GUIDES, newestFor, PHONES, systemOf, SYSTEMS } from './systems.ts';

const PLATFORMS = Object.keys(SYSTEMS) as Platform[];

/** The files of a release as buttons; the first one is the one most people need. */
function Files({ files }: Readonly<{ files: readonly ReleaseFile[] }>) {
  return (
    <Stack component="ul" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>
      {files.map((f, i) => (
        <li key={f.url}>
          <Button component="a" href={f.url} rel="noreferrer" variant={i === 0 ? 'contained' : 'outlined'} color="inherit" startIcon={<Download />}>
            {t('Download for {{system}}, {{processor}}', { system: SYSTEMS[f.platform], processor: t(ARCH[f.arch] ?? f.arch) })}
          </Button>
          <Typography variant="caption" component="div" color="text.secondary" sx={{ mt: 0.5, overflowWrap: 'anywhere' }}>{[f.name, f.size > 0 && fileSize(f.size)].filter(Boolean).join(' · ')}</Typography>
          {f.sha256 && <Typography variant="caption" component="div" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>SHA-256: {f.sha256}</Typography>}
        </li>
      ))}
    </Stack>
  );
}

function Install({ platform }: Readonly<{ platform: Platform }>) {
  const guide = GUIDES[platform];
  const last = [t('Sign in: the app opens the login page of your organization in the browser. It never sees your password.'), t('Read the consent text and accept it. Nothing is recorded before that.')];
  return (
    <Stack spacing={2}>
      <Box component="ol" aria-label={t('Steps')} sx={{ m: 0, pl: 3, display: 'grid', gap: 0.75 }}>
        {[...guide.steps.map((s) => t(s)), ...last].map((step) => <Typography key={step} component="li" variant="body2" sx={{ maxWidth: '75ch' }}>{step}</Typography>)}
      </Box>
      <div>
        <Typography variant="h3">{t('What the system may ask you to allow')}</Typography>
        <Box component="ul" sx={{ mt: 0.5, mb: 0, pl: 3 }}>{guide.permissions.map((p) => <Typography key={p} component="li" variant="body2" sx={{ maxWidth: '75ch' }}>{t(p)}</Typography>)}</Box>
      </div>
      <KeyValues items={[[t('You need'), t(guide.needs)], [t('Connection'), t('Any. Without one the app keeps your time and sends it later.')]]} />
    </Stack>
  );
}

function Older({ releases }: Readonly<{ releases: readonly Release[] }>) {
  return (
    <Card title={t('All versions')}>
      <Stack component="ul" spacing={2} sx={{ m: 0, p: 0, listStyle: 'none' }}>
        {releases.map((r) => (
          <li key={r.version}>
            <Typography variant="h3">{r.version}{r.publishedAt ? <Typography component="span" variant="caption" color="text.secondary"> · {moment(r.publishedAt)}</Typography> : null}</Typography>
            {r.notes && <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere', maxWidth: '75ch' }}>{r.notes}</Typography>}
            <Stack direction="row" useFlexGap sx={{ flexWrap: 'wrap', columnGap: 2 }}>
              {r.files.map((f) => <Link key={f.url} href={f.url} rel="noreferrer" variant="body2" sx={{ py: 0.5, overflowWrap: 'anywhere' }}>{f.name}</Link>)}
            </Stack>
          </li>
        ))}
      </Stack>
    </Card>
  );
}

/** Everything about the app's files. Public: no organization, nobody signed in. */
export function AppFiles({ userAgent = navigator.userAgent }: Readonly<{ userAgent?: string }>) {
  const here = systemOf(userAgent);
  const [platform, setPlatform] = useState<Platform>(here ?? 'win32');
  const state = useApi<{ releases: Release[] }>('/api/device/releases');
  return (
    <Loaded state={state}>{({ releases }) => {
      const newest = newestFor(releases, platform);
      return (
        <Stack spacing={2}>
          {!here && <Alert severity="info">{t('The app runs on computers and phones. Open this page on the one you work with.')}</Alert>}
          <Card title={t('Time Tracker for {{system}}', { system: SYSTEMS[platform] })}>
            <Stack spacing={2}>
              <ToggleButtonGroup exclusive value={platform} onChange={(_, next: Platform | null) => next && setPlatform(next)} aria-label={t('System')}>
                {PLATFORMS.map((p) => <ToggleButton key={p} value={p}>{SYSTEMS[p]}{p === here ? ` ${PHONES.has(p) ? t('(this phone)') : t('(this computer)')}` : ''}</ToggleButton>)}
              </ToggleButtonGroup>
              {newest ? <><Typography variant="body2">{t('Version {{version}}', { version: newest.release.version })}</Typography><Files files={newest.files} /></> : <Empty>{t('There is no file for this system yet.')}</Empty>}
            </Stack>
          </Card>
          <Card title={t('How to install it')}><Install platform={platform} /></Card>
          {releases.length > 0 && <Older releases={releases} />}
        </Stack>
      );
    }}</Loaded>
  );
}

/** Where this person stands before the first session. */
function Ready({ me }: Readonly<{ me: Me }>) {
  const { org } = usePortal();
  const mine = <Link component={To} to={sectionPath(org.slug, 'my-time')}>{t('My time')}</Link>;
  const steps: Array<[boolean, string, ReactNode]> = [
    [me.access?.active === true, t('You have access'), t('An owner or admin of {{org}} gives it on the People page.', { org: org.name })],
    [Boolean(me.devices?.length), t('The app is installed and signed in'), t('Download it below. It opens your login page by itself.')],
    [Boolean(me.consent?.acceptedAt), t('You accepted the consent text'), <>{t('The app shows it, and it is here too:')} {mine}</>],
  ];
  return (
    <Card title={t('Before you start')}>
      <Stack spacing={2}>
        <Box component="ul" sx={{ m: 0, p: 0, listStyle: 'none', display: 'grid', gap: 1.5, gridTemplateColumns: { md: 'repeat(3, 1fr)' } }}>
          {steps.map(([done, name, hint]) => (
            <Stack key={name} component="li" direction="row" spacing={1}>
              {done ? <CheckCircle color="success" titleAccess={t('Done')} /> : <RadioButtonUnchecked color="disabled" titleAccess={t('To do')} />}
              <div><Typography variant="subtitle2" component="p">{name}</Typography>{!done && <Typography variant="body2" color="text.secondary">{hint}</Typography>}</div>
            </Stack>
          ))}
        </Box>
        {me.login && <Typography variant="body2">{t('When the app asks for your organization, enter')} <strong>{me.login}</strong>.</Typography>}
      </Stack>
    </Card>
  );
}

export function Downloads({ title }: Readonly<{ title: string }>) {
  return (
    <Frame title={title} description={t('The app that records your time. Install it on every computer you work with.')}>
      {(me) => <Stack spacing={2}><Ready me={me} /><AppFiles /></Stack>}
    </Frame>
  );
}

/** `/downloads`, without signing in. */
export function DownloadPage() {
  return (
    <Box component="main" sx={{ minHeight: '100vh', bgcolor: 'background.default', py: { xs: 2, sm: 5 }, px: 2 }}>
      <Stack spacing={2} sx={{ maxWidth: 880, mx: 'auto' }}>
        <div>
          <Typography variant="h1">{t('Get the Time Tracker')}</Typography>
          <Typography variant="body2" color="text.secondary">{t('The app that records your work time. Your organization decides what it records, and you read it before it starts.')}</Typography>
        </div>
        <AppFiles />
        <Box><Link href="/" variant="body2">{t('Open the portal')}</Link></Box>
      </Stack>
    </Box>
  );
}
