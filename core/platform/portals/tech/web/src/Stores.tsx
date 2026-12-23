/**
 * Store status: every app in the App Store or Google Play in one table, as the stores themselves say (Integrations
 * reads them with the organization's own store keys). Each app opens on its checklist, with the exact fix of every
 * item, the countries it is sold in, its listing, the listing files of the repository and App Review.
 */
import { DataTable, DetailDrawer, formatDateTime, PanelSection, request, SectionHeader, StatusChip, useParam, usePortal, type DataColumn } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import AlertTitle from '@mui/material/AlertTitle';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { pushCountries, storePath, storeStatusPath, syncFiles, type CheckItem, type StoreDetail, type StoreRow } from './api.ts';
import { Loaded, Rows, useAct } from './common.tsx';
import { ListingSection, ReviewSection, State, StoreSettingsForm } from './StoreForms.tsx';

function Blockers({ row }: Readonly<{ row: StoreRow }>) {
  if (row.blockers.length === 0) return <StatusChip label={row.warnings ? `Ready, ${row.warnings} to look at` : 'Ready'} tone="good" />;
  return (
    <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>
      {row.blockers.map((b) => <Tooltip key={b.key} title={b.fix || b.detail}><span><StatusChip label={b.label} tone="bad" /></span></Tooltip>)}
    </Stack>
  );
}

export function StoreStatus({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [opened, setOpened] = useParam('app');
  const { busy, act } = useAct();
  const columns: DataColumn<StoreRow>[] = [
    { field: 'name', header: 'App', hideable: false, render: (r) => <div>{r.name}<Typography variant="caption" color="text.secondary" component="div">{r.identifier}</Typography></div> },
    { field: 'store', header: 'Store', type: 'enum', options: [{ value: 'App Store', label: 'App Store' }, { value: 'Google Play', label: 'Google Play' }] },
    { field: 'version', header: 'Newest build', value: (r) => r.version ?? '—' },
    { field: 'storeState', header: 'Store says', value: (r) => r.storeState || '—' },
    { field: 'liveVersion', header: 'Live version', value: (r) => r.liveVersion || '—' },
    { field: 'lastSent', header: 'Last sent', type: 'datetime', render: (r) => (r.lastSent ? `${r.lastSentVersion} · ${formatDateTime(r.lastSent)}` : '—') },
    { field: 'blockers', header: 'What stops the next release', sortable: false, filterable: false, value: (r) => r.blockers.map((b) => b.label).join(', '), render: (r) => <Blockers row={r} /> },
    { field: 'open', header: '', sortable: false, filterable: false, exportable: false, render: (r) => <Button color="inherit" aria-label={`Open ${r.name} in ${r.store}`} onClick={() => setOpened(r.id)}>Open</Button> },
  ];
  return (
    <Loaded<{ items: StoreRow[] }> path={storeStatusPath(org.slug)}>
      {({ items }, reload) => (
        <Stack spacing={2}>
          <SectionHeader
            title={title}
            description="Every app in the App Store and Google Play: the newest build, what the store says, when it was last sent and what stops the next release. The stores are read with the keys kept in Integrations."
            actions={<Button variant="outlined" color="inherit" disabled={busy} onClick={() => void act(() => request(storeStatusPath(org.slug, true)).then(reload), 'The stores were read again.')}>Read the stores again</Button>}
          />
          <DataTable<StoreRow>
            tableId="tech-store-status" ariaLabel="Apps in the stores" columns={columns} rows={items} getRowId={(r) => r.id}
            emptyText="No app in a store yet. Add an Android or iOS app under Mobile apps." searchPlaceholder="Search apps"
          />
          <DetailDrawer open={opened !== null} onClose={() => setOpened(null)} title={items.find((a) => a.id === opened)?.name ?? 'App'} width="md">
            {opened && (
              <Loaded<StoreDetail> path={storePath(org.slug, opened)}>
                {(d, again) => <StorePanel detail={d} reload={() => { again(); reload(); }} />}
              </Loaded>
            )}
          </DetailDrawer>
        </Stack>
      )}
    </Loaded>
  );
}

const GUIDE = [
  'In Apple Business Manager, find the organization ID of each organization that gets the app (Preferences → Enrollment information).',
  'In App Store Connect open the app, then Pricing and Availability → App Distribution Methods, and choose Private (custom app).',
  'Add each organization ID there. Only those organizations see the app; nobody else can find it.',
  'Send the version to App Review here as usual. Once approved, each organization gets it in Apple Business Manager → Apps and Books.',
];

/** What to do before a custom app goes out: the organizations are named only in Apple's own console. */
export function CustomAppGuide() {
  return (
    <Alert severity="info">
      <AlertTitle>Custom app guide</AlertTitle>
      <Stack component="ol" sx={{ pl: 2.5, my: 0 }}>{GUIDE.map((step) => <li key={step}>{step}</li>)}</Stack>
      <Link href="https://business.apple.com" target="_blank" rel="noreferrer">Open Apple Business Manager</Link>
    </Alert>
  );
}

function Checklist({ items }: Readonly<{ items: CheckItem[] }>) {
  return (
    <Rows
      label="Checklist" head={['Check', 'State', 'What the store says', 'How to fix it']} empty="Nothing to check."
      rows={items.map((c) => ({ key: c.key, cells: [c.label, <State key="s" value={c.state} />, c.detail, c.fix || '—'] }))}
    />
  );
}

function StorePanel({ detail, reload }: Readonly<{ detail: StoreDetail; reload: () => void }>) {
  const { org } = usePortal();
  const { busy, act } = useAct();
  const { app, settings, canManage } = detail;
  const ios = app.platform === 'ios';
  const run = (work: (org: string, app: string) => Promise<{ message: string }>) => act(async () => {
    const said = await work(org.slug, app.id);
    reload();
    return said;
  }, ios ? 'Done. The App Store has it.' : 'Done. Google Play has it.');
  const stopped = detail.checklist.filter((c) => c.state === 'stop').length;
  return (
    <>
      <PanelSection title="Checklist">
        <Stack spacing={1}>
          <Typography variant="body2" color="text.secondary">
            {stopped ? `${stopped} things stop the next release.` : 'Nothing stops the next release.'} Read {formatDateTime(detail.readAt)}.
          </Typography>
          <Checklist items={detail.checklist} />
          <Stack direction="row"><Button color="inherit" disabled={busy} onClick={() => void act(() => request(storePath(org.slug, app.id, true)).then(reload), 'The store was read again.')}>Read the store again</Button></Stack>
          {ios && settings.distribution === 'custom' && <CustomAppGuide />}
        </Stack>
      </PanelSection>
      <PanelSection title="Countries">
        <Stack spacing={1} sx={{ alignItems: 'flex-start' }}>
          <Typography variant="body2">{settings.countries === 'all' ? 'Sold in every country the store has.' : `Sold only in ${settings.territories.join(', ')}.`}</Typography>
          {ios
            ? canManage && <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void run(pushCountries)}>Push the countries to the App Store</Button>
            : <Typography variant="caption" color="text.secondary">Google Play lets no other tool change the countries: set them in Play Console → Test and release → Production → Countries / regions.</Typography>}
        </Stack>
      </PanelSection>
      <PanelSection title="Store settings"><StoreSettingsForm app={app} settings={settings} disabled={!canManage} onSaved={reload} /></PanelSection>
      <PanelSection title="Store listing"><ListingSection app={app} listings={detail.listings} canManage={canManage} onChanged={reload} /></PanelSection>
      <PanelSection title="Listing files in the repository">
        <Stack spacing={1} sx={{ alignItems: 'flex-start' }}>
          <Typography variant="body2">
            {settings.repo
              ? `${settings.repo}, folder ${settings.path}, branch ${settings.ref}: fastlane's ${ios ? 'metadata/<language>/ and screenshots/<language>/' : 'metadata/android/<language>/'} folders.`
              : 'Name the repository in Store settings. Integrations reads it through your GitHub connection.'}
          </Typography>
          {canManage && <Button variant="outlined" color="inherit" disabled={busy || !settings.repo} onClick={() => void run(syncFiles)}>Sync from the repository</Button>}
        </Stack>
      </PanelSection>
      {ios && <PanelSection title="App Review"><ReviewSection app={app} reviews={detail.reviews} canManage={canManage} onSent={reload} /></PanelSection>}
      {!canManage && <Alert severity="info" sx={{ mt: 2 }}>Only owners and admins change what the stores have.</Alert>}
    </>
  );
}
