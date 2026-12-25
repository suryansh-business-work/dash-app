/** The forms of the Mobile apps page: an app, a build, a release with its checks, and where a release stands. */
import { FormCheckbox, FormDate, FormDialog, FormNumber, FormSelect, FormText, usePortal, useSchemaForm, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { addBuild, checkRelease, moveRelease, saveApp, startRelease, type AppBuild, type AppRelease, type Checked, type StoreApp } from './api.ts';
import { message, Status, More } from './common.tsx';
import { appSchema, buildSchema, ENVIRONMENT_LABELS, moveReleaseSchema, PLATFORMS, releaseSchema, TRACKS } from './schemas.ts';

type Closing = { onClose: () => void; onDone: () => void };
const options = (labels: Record<string, string>) => Object.entries(labels).map(([value, label]) => ({ value, label }));

export function AppDialog({ app, onClose, onDone }: Readonly<Closing & { app: StoreApp | null }>) {
  const { org } = usePortal();
  const form = useSchemaForm(appSchema, {
    defaultValues: {
      name: app?.name ?? '', platform: app?.platform ?? 'android', identifier: app?.identifier ?? '', storeUrl: app?.storeUrl ?? '',
      minimumVersion: app?.minimumVersion ?? '', notice: app?.notice ?? '',
    },
    onSubmit: async (values) => {
      await saveApp(org.slug, app?.id ?? null, values);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={app ? `Change ${app.name}` : 'Add an app'} submitLabel={app ? 'Save' : 'Add'} onClose={onClose}>
      <FormText name="name" label="Name" />
      <FormSelect name="platform" label="Platform" options={options(PLATFORMS)} />
      <FormText name="identifier" label="Name in the store" hint="The package name or bundle id, such as com.example.shop." />
      <More title={t('Store and updates')}>
        <FormText name="storeUrl" label="Store page" hint="Where people get the update." />
        <FormText name="minimumVersion" label="Oldest version that still works" hint="Older ones are told they must update. Leave it empty for none." />
        <FormText name="notice" label="What people with an old version read" hint="Leave it empty for the usual words." multiline minRows={2} />
      </More>
    </FormDialog>
  );
}

const BUILT = [{ value: 'built', label: 'Built' }, { value: 'failed', label: 'Failed' }];
const PLACES = { production: ENVIRONMENT_LABELS.production!, staging: ENVIRONMENT_LABELS.staging! };

export function BuildDialog({ app, last, onClose, onDone }: Readonly<Closing & { app: StoreApp; last: AppBuild | undefined }>) {
  const { org } = usePortal();
  const form = useSchemaForm(buildSchema, {
    defaultValues: {
      version: '', number: last ? String(last.number + 1) : '1', environment: 'production', status: 'built', identifier: app.identifier, commit: '', url: '',
      signingExpires: last?.signingExpires ?? '', notes: '',
    },
    onSubmit: async (build) => {
      await addBuild(org.slug, app.id, build);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Add a build" description="A build server adds its builds by itself with an API key." submitLabel="Add" onClose={onClose}>
      <FormText name="version" label="Version" />
      <FormNumber name="number" label="Build number" hint="The stores take a higher one each time." />
      <FormSelect name="environment" label="Built for" options={options(PLACES)} />
      <FormSelect name="status" label="State" options={BUILT} />
      <FormText name="identifier" label="Name inside the build" hint="Has to be the app's name in the store." />
      <More title={t('Signing, file and notes')}>
        <FormDate name="signingExpires" label="Signing ends on" hint="The last day of the certificate or profile it was signed with." />
        <FormText name="url" label="Link to the file" />
        <FormText name="commit" label="Commit" />
        <FormText name="notes" label="What is new" multiline minRows={3} />
      </More>
    </FormDialog>
  );
}

/** What has to be right before a build goes out, as the server sees it now. */
function Checks({ result }: Readonly<{ result: Checked }>) {
  return (
    <Box component="ul" aria-label="Checks" sx={{ m: 0, p: 0, listStyle: 'none' }}>
      {result.checks.map((c) => (
        <Stack key={c.key} component="li" direction="row" sx={{ alignItems: 'flex-start', gap: 1, py: 0.5 }}>
          <Box sx={{ minWidth: 92 }}><Status value={c.state} /></Box>
          <Box>
            <Typography variant="body2">{c.label}</Typography>
            <Typography variant="caption" color="text.secondary">{c.detail}</Typography>
          </Box>
        </Stack>
      ))}
    </Box>
  );
}

export function ReleaseDialog({ app, builds, canManage, onClose, onDone }: Readonly<Closing & { app: StoreApp; builds: AppBuild[]; canManage: boolean }>) {
  const { org } = usePortal();
  const versionOf = (id: string) => builds.find((b) => b.id === id)?.version;
  const form = useSchemaForm(releaseSchema(versionOf), {
    defaultValues: { build: builds[0]!.id, track: 'testing', notes: '', accept: false, confirm: '' },
    onSubmit: async (plan) => {
      await startRelease(org.slug, app.id, plan);
      onDone();
    },
  });
  const [build, track, notes] = [form.watch('build'), form.watch('track'), form.watch('notes')];
  const hasNotes = notes.trim() !== '';
  const [result, setResult] = useState<Checked | null>(null);
  const [problem, setProblem] = useState('');
  // Checked again when the build, the track or whether there are notes changes; only the newest answer counts.
  useEffect(() => {
    let current = true;
    setResult(null);
    setProblem('');
    checkRelease(org.slug, app.id, { build, track, notes: hasNotes ? 'written' : '' }).then(
      (r) => { if (current) setResult(r); },
      (e: unknown) => { if (current) setProblem(message(e)); },
    );
    return () => { current = false; };
  }, [org.slug, app.id, build, track, hasNotes]);
  return (
    <FormDialog form={form} title="Release a build" description="The checks run again when you go on. Send the build to the store yourself; this writes down where it stands." submitLabel="Release" onClose={onClose}>
      <FormSelect name="build" label="Build" options={builds.map((b) => ({ value: b.id, label: `${b.version} (${b.number})` }))} />
      <FormSelect name="track" label="For" options={options(TRACKS).filter((t) => canManage || t.value === 'testing')} />
      <FormText name="notes" label="What is new" hint="Empty takes the words of the build." multiline minRows={2} />
      {problem && <Alert severity="error">{problem}</Alert>}
      {result && <Checks result={result} />}
      {result?.verdict === 'stop' && <Alert severity="error">This release cannot go out until what stops it is fixed.</Alert>}
      {result?.verdict === 'warn' && <FormCheckbox name="accept" label="I read the warnings and go on" />}
      {track === 'production' && <FormText name="confirm" label={`Type ${versionOf(build)} to release it to everyone`} />}
    </FormDialog>
  );
}

const LABELS: Record<string, string> = { 'rolling-out': 'Rolling out to some people', live: 'Live for everyone', rejected: 'Rejected by the store', cancelled: 'Cancelled', halted: 'Halted' };
/** Where a release may go from where it is; the server has the same list. */
export const NEXT: Record<string, string[]> = {
  submitted: ['rolling-out', 'live', 'rejected', 'cancelled'],
  'rolling-out': ['rolling-out', 'live', 'halted'],
  halted: ['rolling-out', 'cancelled'],
};

export function MoveDialog({ app, release: r, onClose, onDone }: Readonly<Closing & { app: StoreApp; release: AppRelease }>) {
  const { org } = usePortal();
  const form = useSchemaForm(moveReleaseSchema, {
    defaultValues: { state: NEXT[r.state]![0]!, percent: String(r.percent || 10), why: '' },
    onSubmit: async ({ state, percent, why }) => {
      await moveRelease(org.slug, app.id, r.id, { state, why, percent: state === 'rolling-out' ? percent : undefined });
      onDone();
    },
  });
  const state = form.watch('state');
  return (
    <FormDialog form={form} title={`Where ${r.version} stands`} submitLabel="Save" onClose={onClose}>
      <FormSelect name="state" label="It is now" options={NEXT[r.state]!.map((value) => ({ value, label: LABELS[value]! }))} />
      {state === 'rolling-out' && <FormNumber name="percent" label="How many of 100 people get it" />}
      {['rejected', 'halted', 'cancelled'].includes(state) && <FormText name="why" label="Why" multiline minRows={2} />}
    </FormDialog>
  );
}
