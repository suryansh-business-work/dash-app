/** Build and release: makes the apps of the business, hands out their files, and sends builds to the stores. */
import {
  act, Card, Empty, FormDialog, FormNumber, FormRadio, FormText, Loaded, moment, Page, QrCode, RecordChoice, Rows, rules, send, Side, useApi, useDesk, useFormScope, usePolling, useSchemaForm, y,
  type PortalRecord, type Tone,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import type { FileKind, Studio as Data } from './api.ts';

const TONES: Readonly<Record<string, Tone>> = {
  queued: 'warn', running: 'info', built: 'good', failed: 'bad', cancelled: 'warn', asked: 'warn', sending: 'info', live: 'good', halted: 'bad', declined: 'bad',
};
const Status = ({ module, of }: Readonly<{ module: string; of: PortalRecord }>) => <RecordChoice module={module} value={of.values.status} tones={TONES} />;
export const text = (r: PortalRecord, key: string) => String(r.values[key] ?? '');
const FILES: readonly FileKind[] = ['apk', 'aab', 'ipa'];
const PHONES = [{ value: '', label: 'Both' }, { value: 'android', label: 'Android' }, { value: 'ios', label: 'iPhone' }];
const TRACKS = [{ value: 'internal', label: 'Testers' }, { value: 'production', label: 'Everyone, after an owner or admin says yes' }];
const VERSION = /^\d{1,4}(\.\d{1,4}){1,2}$/;

type Asking = Readonly<{ onDone: () => void; onClose: () => void }>;

/** The version after this one: `1.2.0` gives `1.3.0`. */
export const nextVersion = (last: string): string => {
  const [a, b] = last.split('.').map(Number);
  return VERSION.test(last) ? `${a}.${Number(b) + 1}.0` : '1.0.0';
};

const buildSchema = y.object({ platform: y.string().default(''), version: y.string().trim().required('Write the version.').matches(VERSION, 'Use a version such as 1.2.0.') });

function BuildDialog({ app, onDone, onClose }: Asking & { app: PortalRecord }) {
  const { api } = useDesk('studio');
  const form = useSchemaForm(buildSchema, {
    defaultValues: { platform: '', version: nextVersion(text(app, 'latest')) },
    onSubmit: async (v) => { await send('POST', api('builds'), { ...v, app: app.id }); onDone(); },
  });
  return (
    <FormDialog title={`Make ${text(app, 'name')}`} description="It takes about half an hour. You can leave this page." form={form} submitLabel="Make it" onClose={onClose}>
      <FormRadio name="platform" label="For" row options={PHONES} />
      <FormText name="version" label="Version" required hint="People see it in the store." />
    </FormDialog>
  );
}

const percent = () => y.number().required('Use 1 to 100.').integer('Use 1 to 100.').min(1, 'Use 1 to 100.').max(100, 'Use 1 to 100.');
const releaseSchema = y.object({ track: y.string().required(), percent: percent(), note: rules.text(500) });

function Part() {
  return useFormScope().watch('track') === 'production' ? <FormNumber name="percent" label="Percent of people who get it first" required /> : null;
}

function ReleaseDialog({ build, onDone, onClose }: Asking & { build: PortalRecord }) {
  const { api } = useDesk('studio');
  const form = useSchemaForm(releaseSchema, {
    defaultValues: { track: 'internal', percent: '100', note: '' },
    onSubmit: async (v) => { await send('POST', api('releases'), { ...v, build: build.id }); onDone(); },
  });
  return (
    <FormDialog title={`Release ${text(build, 'label')}`} form={form} submitLabel="Release it" onClose={onClose}>
      <FormRadio name="track" label="Who gets it" options={TRACKS} />
      {build.values.platform === 'android' && <Part />}
      <FormText name="note" label="What is new" multiline hint="People read it in the store." />
    </FormDialog>
  );
}

const moreSchema = y.object({ percent: percent() });
function MoreDialog({ release, onDone, onClose }: Asking & { release: PortalRecord }) {
  const { api } = useDesk('studio');
  const form = useSchemaForm(moreSchema, {
    defaultValues: { percent: '100' },
    onSubmit: async (v) => { await send('POST', api(`releases/${release.id}/percent`), v); onDone(); },
  });
  return <FormDialog title="How many people get it now?" form={form} submitLabel="Go on" onClose={onClose}><FormNumber name="percent" label="Percent of people" required hint={`Until now: ${text(release, 'percent')}.`} /></FormDialog>;
}

const noSchema = y.object({ why: rules.text(300) });
function NoDialog({ release, onDone, onClose }: Asking & { release: PortalRecord }) {
  const { api } = useDesk('studio');
  const form = useSchemaForm(noSchema, {
    defaultValues: { why: '' },
    onSubmit: async (v) => { await send('POST', api(`releases/${release.id}/decide`), { ...v, yes: false }); onDone(); },
  });
  return <FormDialog title="Say no to this release?" form={form} submitLabel="Say no" danger onClose={onClose}><FormText name="why" label="Why" /></FormDialog>;
}

/** What a dialog is open for. */
type Open = { kind: 'build' | 'release' | 'more' | 'no' | 'log' | 'link'; of: PortalRecord; url?: string };

function Shown({ title, onClose, children }: Readonly<{ title: string; onClose: () => void; children: ReactNode }>) {
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm">
      <DialogTitle>{title}</DialogTitle>
      <DialogContent dividers>{children}</DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

function Builds({ builds, setOpen, reload }: Readonly<{ builds: PortalRecord[]; setOpen: (o: Open) => void; reload: () => void }>) {
  const { api, boss } = useDesk('studio');
  const link = (b: PortalRecord, kind: FileKind) => void act(async () => {
    const { url } = await send<{ url: string }>('POST', api(`builds/${b.id}/link/${kind}`));
    setOpen({ kind: 'link', of: b, url });
  }, 'The link works for a week.');
  const cancel = (b: PortalRecord) => void act(() => send('POST', api(`builds/${b.id}/cancel`)), 'It is cancelled.').then(reload);
  const signed = (b: PortalRecord) => b.values.status === 'built' && b.values.signed === true;
  return (
    <Rows
      label="Builds" empty="No app was made yet." rows={builds} id={(b) => b.id}
      columns={[
        { label: 'Build', cell: (b) => text(b, 'label') }, { label: 'For', cell: (b) => (b.values.platform === 'ios' ? 'iPhone' : 'Android') }, { label: 'Since', cell: (b) => moment(b.createdAt) },
        { label: 'Status', cell: (b) => <><Status module="builds" of={b} />{b.values.error ? <Typography variant="body2" color="text.secondary">{text(b, 'error')}</Typography> : null}</> },
        {
          label: 'What you can do',
          cell: (b) => (
            <Stack direction="row" spacing={0.5} useFlexGap sx={{ flexWrap: 'wrap' }}>
              {FILES.filter((k) => b.values[k]).map((k) => <Button key={k} size="small" aria-label={`${k.toUpperCase()} of ${text(b, 'label')}`} onClick={() => link(b, k)}>{k.toUpperCase()}</Button>)}
              {signed(b) && <Button size="small" onClick={() => setOpen({ kind: 'release', of: b })}>Release</Button>}
              {b.values.log ? <Button size="small" color="inherit" onClick={() => setOpen({ kind: 'log', of: b })}>Words of the machine</Button> : null}
              {boss && ['queued', 'running'].includes(text(b, 'status')) && <Button size="small" color="error" onClick={() => cancel(b)}>Cancel</Button>}
            </Stack>
          ),
        },
      ]}
    />
  );
}

function Releases({ releases, setOpen, reload }: Readonly<{ releases: PortalRecord[]; setOpen: (o: Open) => void; reload: () => void }>) {
  const { api, boss } = useDesk('studio');
  const post = (r: PortalRecord, what: string, body: object, done: string) => void act(() => send('POST', api(`releases/${r.id}/${what}`), body), done).then(reload);
  /** Google Play gives a release to more people, or stops it, while not everyone has it. */
  const open = (r: PortalRecord) => r.values.platform === 'android' && r.values.track === 'production' && ['live', 'halted'].includes(text(r, 'status')) && Number(r.values.percent) < 100;
  return (
    <Rows
      label="Releases" empty="Nothing went to a store yet." rows={releases} id={(r) => r.id}
      columns={[
        { label: 'Release', cell: (r) => text(r, 'label') }, { label: 'Goes to', cell: (r) => (r.values.track === 'production' ? `${text(r, 'percent')} % of people` : 'Testers') }, { label: 'Asked by', cell: (r) => text(r, 'askedBy') },
        { label: 'Status', cell: (r) => <><Status module="releases" of={r} /><Typography variant="body2" color="text.secondary">{text(r, 'error') || text(r, 'why')}</Typography></> },
        {
          label: 'What you can do',
          cell: (r) => boss && (
            <Stack direction="row" spacing={0.5}>
              {r.values.status === 'asked' && <Button size="small" onClick={() => post(r, 'decide', { yes: true }, 'It is on its way to the store.')}>Say yes</Button>}
              {r.values.status === 'asked' && <Button size="small" color="error" onClick={() => setOpen({ kind: 'no', of: r })}>Say no</Button>}
              {open(r) && <Button size="small" onClick={() => setOpen({ kind: 'more', of: r })}>To more people</Button>}
              {open(r) && r.values.status === 'live' && <Button size="small" color="error" onClick={() => post(r, 'percent', { percent: 0 }, 'It is being halted.')}>Halt</Button>}
            </Stack>
          ),
        },
      ]}
    />
  );
}

/** The app's icon, its newest version and its places in the stores. */
export function AppFace({ app, children }: Readonly<{ app: PortalRecord; children: ReactNode }>) {
  const { org } = useDesk('studio');
  const icon = app.values.icon as { id: string } | undefined;
  const store = (key: string, label: string) => (app.values[key] ? <Link href={text(app, key)} target="_blank" rel="noreferrer">{label}</Link> : null);
  return (
    <>
      {icon
        ? <Box component="img" alt="" src={`/api/o/${org}/files/${icon.id}`} sx={{ width: 64, height: 64, borderRadius: 2 }} />
        : <Box sx={{ width: 64, height: 64, borderRadius: 2, bgcolor: text(app, 'color') || 'action.hover' }} />}
      <Stack sx={{ flex: 1, minWidth: 0 }}>
        {children}
        <Stack direction="row" spacing={1}>{store('playUrl', 'Google Play')}{store('appStoreUrl', 'App Store')}</Stack>
      </Stack>
    </>
  );
}

/** A file's link, for this device or as a code for a phone. */
export function FileLink({ title, url, onClose }: Readonly<{ title: string; url: string; onClose: () => void }>) {
  return (
    <Shown title={title} onClose={onClose}>
      <Stack spacing={2} sx={{ alignItems: 'center' }}><QrCode text={url} size={200} /><Typography>Scan it with the phone, or open the link.</Typography><Link href={url} sx={{ overflowWrap: 'anywhere' }}>Download the file</Link></Stack>
    </Shown>
  );
}

function AppCard({ app, onBuild }: Readonly<{ app: PortalRecord; onBuild: () => void }>) {
  const { boss, open } = useDesk('studio');
  return (
    <Card title={text(app, 'name')} action={<Button size="small" color="inherit" onClick={() => open('apps', `/${app.id}`)}>Edit</Button>}>
      <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}>
        <AppFace app={app}>
          <Typography variant="body2">{text(app, 'latest') ? `Version ${text(app, 'latest')}` : 'Not in a store yet'}</Typography>
          <Typography variant="body2" color="text.secondary">{`${Number(app.values.devices ?? 0)} phones in the last 30 days`}</Typography>
        </AppFace>
        <Button variant="contained" disabled={!boss} onClick={onBuild}>Make it</Button>
      </Stack>
    </Card>
  );
}

function Desk({ data, reload }: Readonly<{ data: Data; reload: () => void }>) {
  const [open, setOpen] = useState<Open | null>(null);
  const onClose = () => setOpen(null);
  const asking = { onClose, onDone: () => { onClose(); reload(); } };
  return (
    <>
      {data.apps.length > 0 ? <Side>{data.apps.map((a) => <AppCard key={a.id} app={a} onBuild={() => setOpen({ kind: 'build', of: a })} />)}</Side> : <Empty>Add your first app: its name, icon and ids.</Empty>}
      <Card title="Builds"><Builds builds={data.builds} setOpen={setOpen} reload={reload} /></Card>
      <Card title="Releases"><Releases releases={data.releases} setOpen={setOpen} reload={reload} /></Card>
      {open?.kind === 'build' && <BuildDialog app={open.of} {...asking} />}
      {open?.kind === 'release' && <ReleaseDialog build={open.of} {...asking} />}
      {open?.kind === 'more' && <MoreDialog release={open.of} {...asking} />}
      {open?.kind === 'no' && <NoDialog release={open.of} {...asking} />}
      {open?.kind === 'log' && <Shown title={text(open.of, 'label')} onClose={onClose}><Box component="pre" sx={{ m: 0, fontSize: 12, whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{text(open.of, 'log')}</Box></Shown>}
      {open?.url && <FileLink title={text(open.of, 'label')} url={open.url} onClose={onClose} />}
    </>
  );
}

export function Studio({ title }: Readonly<{ title: string }>) {
  const { api, open } = useDesk('studio');
  const state = useApi<Data>(api('studio'));
  usePolling(state.reload, { intervalMs: 20_000 });
  return (
    <Page title={title} description="Your apps for Android and iPhone, made under your own name and icon." actions={<Button variant="contained" onClick={() => open('apps', '/new')}>New app</Button>}>
      <Loaded state={state}>{(data) => <Desk data={data} reload={state.reload} />}</Loaded>
    </Page>
  );
}
