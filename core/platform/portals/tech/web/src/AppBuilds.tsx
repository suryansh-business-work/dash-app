/** The apps on this server: the files of every app to download, builds of the phone apps, and how many versions stay. */
import { Card, Form, FormDialog, FormSubmit, FormSwitch, FormText, notifySuccess, useApi, usePolling, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { saveSettings } from './api.ts';
import { byteText, Empty, Loading, Problem, Rows, Stats } from './common.tsx';
import { appBuildSchema, installerSettingsSchema } from './schemas.ts';
import { appFile, ask, toolPath, type AppVersion, type InstallerRule, type Installers, type KeptApp, type Ready } from './serverTools.ts';
import { at, JobCard, Reason, reason, ToolPage, WhyDialog } from './ServerTools.tsx';

const ABOUT = 'The install files of every app. The Android apps are built on this server, and each build keeps its file in a folder of its own.';

export function AppBuilds({ title }: Readonly<{ title: string }>) {
  return (
    <ToolPage title={title} description={ABOUT}>
      {(now, reload) => (
        <>
          <Apps now={now} />
          <RuleForm initial={now.installerRule} onSaved={reload} />
        </>
      )}
    </ToolPage>
  );
}

/** `build` without an app builds them all. */
type Open = { what: 'build'; app?: KeptApp } | { what: 'stop' | 'tidy' };

function Apps({ now }: Readonly<{ now: Ready }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Installers>(toolPath(org.slug, 'installers'));
  const [open, setOpen] = useState<Open | null>(null);
  const [older, setOlder] = useState('');
  usePolling(reload, { intervalMs: 3000, enabled: Boolean(data?.job) });
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  if (!data.configured) return <Empty>No folder for the files of apps is set up on this server.</Empty>;
  const { apps, job, last, stray } = data;
  const { keep } = now.installerRule;
  const whole = apps.map((a) => a.versions.filter((v) => v.files.length > 0));
  const chosen = apps.find((a) => a.id === older);
  const close = () => setOpen(null);
  const done = () => { close(); reload(); };
  const build = data.builder && !job && !now.locked;
  const nothingOld = stray === 0 && whole.every((v) => v.length <= keep);
  return (
    <>
      {job && <JobCard job={job} action={<Button color="error" disabled={now.locked} onClick={() => setOpen({ what: 'stop' })}>Stop</Button>} />}
      {!job && last?.status === 'failed' && <Alert severity="error" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{`The last build, ${at(last.finishedAt)}: ${last.error}`}</Alert>}
      {!data.builder && <Alert severity="info">Building apps is not set up on this server. Files that are here can be downloaded.</Alert>}
      <Card title="Apps" action={<Button variant="contained" disabled={!build} onClick={() => setOpen({ what: 'build' })}>Build all Android apps</Button>}>
        <Rows
          label="Apps" head={['App', 'Newest', 'Built', 'Size', 'Download', 'More']} empty="No app is known here."
          rows={apps.map((a) => ({ key: a.id, cells: cells(a, org.slug, build, setOpen, setOlder) }))}
        />
        <Typography variant="body2" color="text.secondary" sx={{ mt: 1.5 }}>
          On an Android phone, open this page and tap Download; the phone asks once to allow apps from the browser. These files are for trying the apps and for your own team, not for Google Play.
          iPhone files are not here, because only a Mac can build them: the Mobile Apps portal has them made once an Apple account is connected.
        </Typography>
      </Card>
      {chosen && <Older app={chosen} onClose={() => setOlder('')} />}
      <Card title="Room on the disk" action={<Button variant="outlined" color="inherit" disabled={now.locked || nothingOld} onClick={() => setOpen({ what: 'tidy' })}>Remove old ones now</Button>}>
        <Stats
          items={[
            ['Versions with files', whole.flat().length], ['Room they take', byteText(whole.flat().reduce((n, v) => n + v.bytes, 0))],
            ['Loose files', stray, 'They belong to no version'],
          ]}
        />
      </Card>
      {open?.what === 'build' && <BuildDialog app={open.app} onClose={close} onDone={done} />}
      {open?.what === 'stop' && (
        <WhyDialog
          title="Stop the build?" danger submitLabel="Stop" done="The build is stopped." description="Apps that are finished stay. The others can be built again."
          run={(why) => ask(org.slug, 'installers/stop', { reason: why })} onClose={close} onDone={done}
        />
      )}
      {open?.what === 'tidy' && (
        <WhyDialog
          title="Remove old installers?" danger submitLabel="Remove" done="Old installers are removed."
          description={`The newest ${keep} versions of each app keep their files, and so does everything from the last day.`}
          run={(why) => ask(org.slug, 'installers/tidy', { keep, reason: why })} onClose={close} onDone={done}
        />
      )}
    </>
  );
}

const SYSTEMS: Record<string, string> = { win: 'Windows', mac: 'Mac', linux: 'Linux' };
/** What a file is for, out of its name: `…-1.2.3-mac-arm64.dmg` is Mac arm64 (dmg). */
function fileText(name: string) {
  const [, system, chip, kind] = /-(win|mac|linux)-(\w+)\.(\w+)$/.exec(name) ?? [];
  if (system) return `${SYSTEMS[system]} ${chip} (${kind})`;
  return name.endsWith('.apk') ? 'Android' : name;
}

function Files({ app, version, org }: Readonly<{ app: KeptApp; version: AppVersion; org: string }>) {
  return (
    <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>
      {version.files.map((f) => (
        <Button
          key={f.name} size="small" variant="outlined" component="a" href={appFile(org, app.id, version.version, f.name)} download={f.name}
          aria-label={`Download ${app.name} ${version.version}, ${fileText(f.name)}`}
        >
          {fileText(f.name)}
        </Button>
      ))}
    </Stack>
  );
}

const small = (text: string) => <Typography variant="caption" color="text.secondary" component="div" sx={{ overflowWrap: 'anywhere' }}>{text}</Typography>;

function cells(a: KeptApp, org: string, build: boolean, open: (o: Open) => void, showOlder: (id: string) => void) {
  const newest = a.versions.find((v) => v.files.length > 0);
  return [
    <div key="n">{a.name}{small(a.about)}</div>,
    newest?.version ?? '—',
    newest ? <div key="b">{at(newest.at)}{newest.by && small(newest.by)}</div> : 'Not yet',
    newest ? byteText(newest.bytes) : '—',
    newest ? <Files key="d" app={a} version={newest} org={org} /> : small(a.buildable ? 'Build it first' : 'Its own workflow sends the files here'),
    <Stack key="m" direction="row" sx={{ gap: 0.5 }}>
      {a.buildable && <Button size="small" color="inherit" disabled={!build} aria-label={`Build ${a.name}`} onClick={() => open({ what: 'build', app: a })}>Build</Button>}
      {a.versions.length > 0 && <Button size="small" color="inherit" aria-label={`All versions of ${a.name}`} onClick={() => showOlder(a.id)}>All versions</Button>}
    </Stack>,
  ];
}

function Older({ app, onClose }: Readonly<{ app: KeptApp; onClose: () => void }>) {
  const { org } = usePortal();
  return (
    <Card title={`All versions of ${app.name}`} action={<Button color="inherit" onClick={onClose}>Close</Button>}>
      <Rows
        label="Versions" head={['Version', 'Built', 'Size', 'Download']} empty="No version was built yet."
        rows={app.versions.map((v) => ({
          key: v.version,
          cells: [
            v.version, at(v.at || v.removed?.at || 0), byteText(v.removed ? v.removed.bytes : v.bytes),
            v.removed ? <Typography key="r" variant="body2" color="text.secondary">Removed {at(v.removed.at)} by {v.removed.by}</Typography>
              : <div key="f"><Files app={app} version={v} org={org.slug} />{v.sha256 && small(`SHA-256 ${v.sha256}`)}</div>,
          ],
        }))}
      />
    </Card>
  );
}

const buildSchema = appBuildSchema.shape({ reason });

function BuildDialog({ app, onClose, onDone }: Readonly<{ app?: KeptApp; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(buildSchema, {
    defaultValues: { version: '', reason: '' },
    onSubmit: async (typed) => {
      await ask(org.slug, 'installers/build', { apps: app ? [app.id] : [], ...typed });
      notifySuccess('The build has started.');
      onDone();
    },
  });
  return (
    <FormDialog
      form={form} title={app ? `Build ${app.name}` : 'Build all Android apps'} submitLabel="Build" onClose={onClose}
      description="One app is built after the other, with a part of the server's memory only. The first build takes longest, because it fetches the tools. A backup waits until the build has ended."
    >
      <FormText name="version" label="Version" placeholder="1.2.0" hint="Leave it empty for the one after the newest." />
      <Reason />
    </FormDialog>
  );
}

function RuleForm({ initial, onSaved }: Readonly<{ initial: InstallerRule; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(installerSettingsSchema, {
    defaultValues: initial,
    onSubmit: async (rule) => {
      await saveSettings(org.slug, 'installers', rule);
      notifySuccess('Saved.');
      onSaved();
    },
  });
  return (
    <Card title="How many stay">
      <Form form={form}>
        <Stack spacing={2}>
          <FormText name="keep" label="Versions that keep their files" hint="From 1 to 20 for each app. The workflow of the desktop app never leaves more than five." />
          <FormSwitch name="auto" label="Remove older ones by themselves" />
          <div><FormSubmit>Save</FormSubmit></div>
        </Stack>
      </Form>
    </Card>
  );
}
