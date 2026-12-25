/** Get the app: where everybody who works here gets the business's phone apps, the newest build of each. */
import { act, Card, Empty, Loaded, moment, Page, send, Side, useApi, useDesk, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Studio } from './api.ts';
import { AppFace, FileLink, text } from './Studio.tsx';

/** The kinds the team itself uses; the rest are for customers. */
const TEAM: readonly string[] = ['salon-team', 'food-team', 'laundry-team', 'rider', 'employee', 'crm'];
const isTeam = (app: PortalRecord) => TEAM.includes(text(app, 'kind'));

/** The newest Android build of an app that still has its file; builds come newest first. */
const newest = (builds: readonly PortalRecord[], app: PortalRecord) => builds.find((b) => b.values.app === app.id && b.values.status === 'built' && b.values.apk);

function AppCard({ app, build, onGet }: Readonly<{ app: PortalRecord; build?: PortalRecord; onGet: (b: PortalRecord) => void }>) {
  return (
    <Card title={text(app, 'name')}>
      <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}>
        <AppFace app={app}>
          <Typography variant="body2">{isTeam(app) ? 'For the team' : 'For customers'}</Typography>
          <Typography variant="body2" color="text.secondary">{build ? `Version ${text(build, 'versionName')} for Android, ${moment(build.createdAt)}` : 'No file for Android yet.'}</Typography>
        </AppFace>
        {build && <Button variant="contained" aria-label={`Get it: ${text(app, 'name')} for Android`} onClick={() => onGet(build)}>Get it</Button>}
      </Stack>
    </Card>
  );
}

function Apps({ data }: Readonly<{ data: Studio }>) {
  const { api } = useDesk('get');
  const [file, setFile] = useState<{ title: string; url: string } | null>(null);
  const get = (b: PortalRecord) => void act(async () => {
    const { url } = await send<{ url: string }>('POST', api(`builds/${b.id}/link/apk`));
    setFile({ title: text(b, 'label'), url });
  }, 'The link works for a week.');
  const apps = [...data.apps.filter(isTeam), ...data.apps.filter((a) => !isTeam(a))];
  if (apps.length === 0) return <Empty>There is no app yet.</Empty>;
  return (
    <>
      <Side>{apps.map((a) => <AppCard key={a.id} app={a} build={newest(data.builds, a)} onGet={get} />)}</Side>
      {file && <FileLink {...file} onClose={() => setFile(null)} />}
    </>
  );
}

export function GetApp({ title }: Readonly<{ title: string }>) {
  const { api } = useDesk('get');
  const state = useApi<Studio>(api('studio'));
  return (
    <Page title={title} description="The business's apps for your phone. On an iPhone, use the App Store.">
      <Loaded state={state}>{(data) => <Apps data={data} />}</Loaded>
    </Page>
  );
}
