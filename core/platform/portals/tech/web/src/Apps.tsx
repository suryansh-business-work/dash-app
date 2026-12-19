/**
 * Mobile apps: the organization's apps in their stores, the builds a build server added, the releases with their checks
 * and how far each one got, and which versions people still use. The stores themselves are not called: somebody sends
 * the build there and writes down here where it stands.
 */
import { Card, DetailDrawer, formatDate, formatDateTime, KeyValues, PanelSection, SectionHeader, useConfirm, useParam, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { AppDialog, BuildDialog, MoveDialog, NEXT, ReleaseDialog } from './AppDialogs.tsx';
import { appPath, appsPath, removeApp, type AppDetail, type AppRelease, type AppRow } from './api.ts';
import { History, Loaded, Rows, Stats, Status, useAct } from './common.tsx';
import { ENVIRONMENT_LABELS, PLATFORMS, TRACKS } from './schemas.ts';

const progress = (r: AppRelease) => (r.state === 'rolling-out' ? `${r.percent}%` : '');

export function Apps({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [opened, setOpened] = useParam('app');
  const [adding, setAdding] = useState(false);
  return (
    <Loaded<{ items: AppRow[]; canManage: boolean }> path={appsPath(org.slug)}>
      {({ items, canManage }, reload) => (
        <Stack spacing={2}>
          <SectionHeader
            title={title} description="Your apps in their stores: the builds, what is checked before a release, how far it got, and which versions people still use."
            actions={canManage && <Button variant="contained" color="inherit" onClick={() => setAdding(true)}>Add an app</Button>}
          />
          <Card>
            <Rows
              label="Apps" head={['App', 'Live version', 'Devices', 'Not on it', 'Release now', 'Open']}
              empty="No app yet. Add one, then let your build server add its builds and the app check in, both with an API key."
              rows={items.map((a) => ({
                key: a.id,
                cells: [
                  <div key="a">{a.name}<Typography variant="caption" color="text.secondary" component="div">{PLATFORMS[a.platform]} · {a.identifier}</Typography></div>,
                  a.latest ?? '—', a.devices, a.outdated,
                  a.running ? <Stack key="r" direction="row" sx={{ alignItems: 'center', gap: 1 }}>{a.running.version} <Status value={a.running.state} /> {progress(a.running)}</Stack> : '—',
                  <Button key="o" color="inherit" aria-label={`Open ${a.name}, ${PLATFORMS[a.platform]}`} onClick={() => setOpened(a.id)}>Open</Button>,
                ],
              }))}
            />
          </Card>
          {adding && <AppDialog app={null} onClose={() => setAdding(false)} onDone={() => { setAdding(false); reload(); }} />}
          <DetailDrawer open={opened !== null} onClose={() => setOpened(null)} title={items.find((a) => a.id === opened)?.name ?? 'App'} width="md">
            {opened && (
              <Loaded<AppDetail> path={appPath(org.slug, opened)}>
                {(d, again) => <One detail={d} reload={() => { again(); reload(); }} onGone={() => { setOpened(null); reload(); }} />}
              </Loaded>
            )}
          </DetailDrawer>
        </Stack>
      )}
    </Loaded>
  );
}

type Asks = 'app' | 'build' | 'release' | AppRelease | null;

function One({ detail, reload, onGone }: Readonly<{ detail: AppDetail; reload: () => void; onGone: () => void }>) {
  const { app, installs, builds, releases, history, canManage } = detail;
  const { org } = usePortal();
  const confirm = useConfirm();
  const { act } = useAct();
  const [asks, setAsks] = useState<Asks>(null);
  const close = () => setAsks(null);
  const done = () => { close(); reload(); };
  const remove = async () => {
    const sure = await confirm({ title: `Remove ${app.name}?`, message: 'Its builds, releases and check-ins go too. The app in the store stays as it is.', confirmLabel: 'Remove', destructive: true });
    if (sure) await act(() => removeApp(org.slug, app.id).then(onGone), 'Removed.');
  };
  const button = (what: ReactNode, onClick: () => void) => <Button variant="outlined" color="inherit" onClick={onClick}>{what}</Button>;
  return (
    <>
      <PanelSection title="What to do">
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
          {button('Add a build', () => setAsks('build'))}
          {builds.length > 0 && button('Release a build', () => setAsks('release'))}
          {canManage && button('Change the app', () => setAsks('app'))}
          {canManage && <Button color="error" onClick={() => void remove()}>Remove</Button>}
        </Stack>
      </PanelSection>
      <PanelSection title="Details">
        <KeyValues
          items={[
            ['Platform', PLATFORMS[app.platform]], ['Name in the store', app.identifier],
            ['Store page', app.storeUrl && <Link key="u" href={app.storeUrl} target="_blank" rel="noreferrer" sx={{ overflowWrap: 'anywhere' }}>{app.storeUrl}</Link>],
            ['Oldest version that still works', app.minimumVersion], ['What people with an old version read', app.notice],
          ]}
        />
      </PanelSection>
      <PanelSection title="Who uses which version">
        <Stats items={[[`Devices in ${installs.days} days`, installs.devices], ['Not on the live version', installs.outdated], ['Must update', installs.blocked], ['Were asked to update', installs.noticed]]} />
        <Rows
          label="Versions" head={['Version', 'Devices', 'Update']} empty="No device checked in yet. The app does that with an API key; API keys shows how."
          rows={installs.versions.map((v) => ({ key: v.version, cells: [v.version, v.count, <Status key="u" value={v.update} />] }))}
        />
        {installs.systems.length > 0 && <Typography variant="caption" color="text.secondary" component="p" sx={{ mt: 1 }}>Systems: {installs.systems.map((s) => `${s.name} (${s.count})`).join(', ')}</Typography>}
      </PanelSection>
      <PanelSection title="Releases">
        <Rows
          label="Releases" head={['Version', 'For', 'State', 'Since', 'Move']} empty="No release yet."
          rows={releases.map((r) => ({
            key: r.id,
            cells: [
              `${r.version} (${r.number})`, TRACKS[r.track], <div key="s"><Status value={r.state} /> {progress(r)}<Typography variant="caption" color="text.secondary" component="div">{r.why}</Typography></div>,
              <div key="a">{formatDateTime(r.changedAt)}<Typography variant="caption" color="text.secondary" component="div">{r.by}</Typography></div>,
              canManage && NEXT[r.state] ? <Button key="m" color="inherit" aria-label={`Move ${r.version} for ${TRACKS[r.track]?.toLowerCase()}`} onClick={() => setAsks(r)}>Move</Button> : '—',
            ],
          }))}
        />
      </PanelSection>
      <PanelSection title="Builds">
        <Rows
          label="Builds" head={['Version', 'For', 'State', 'Signed until', 'Added']} empty="No build yet."
          rows={builds.map((b) => ({
            key: b.id,
            cells: [
              <div key="v">{b.url ? <Link href={b.url} target="_blank" rel="noreferrer">{b.version} ({b.number})</Link> : `${b.version} (${b.number})`}<Typography variant="caption" color="text.secondary" component="div">{b.notes}</Typography></div>,
              ENVIRONMENT_LABELS[b.environment], <Status key="s" value={b.status} />, b.signingExpires ? formatDate(b.signingExpires) : '—',
              <div key="a">{formatDateTime(b.at)}<Typography variant="caption" color="text.secondary" component="div">{b.by}</Typography></div>,
            ],
          }))}
        />
      </PanelSection>
      <PanelSection title="History"><History lines={history} empty="Nothing happened yet." /></PanelSection>
      {!canManage && <Alert severity="info" sx={{ mt: 2 }}>Only owners and admins change the app, release to everyone and move a release.</Alert>}
      {asks === 'app' && <AppDialog app={app} onClose={close} onDone={done} />}
      {asks === 'build' && <BuildDialog app={app} last={builds[0]} onClose={close} onDone={done} />}
      {asks === 'release' && <ReleaseDialog app={app} builds={builds} canManage={canManage} onClose={close} onDone={done} />}
      {asks !== null && typeof asks === 'object' && <MoveDialog app={app} release={asks} onClose={close} onDone={done} />}
    </>
  );
}
