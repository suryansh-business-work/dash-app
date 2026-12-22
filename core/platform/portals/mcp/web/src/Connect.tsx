/** Connect an AI app: the address of each portal, and the steps for Claude, ChatGPT, Cursor and others. */
import { Card, Empty, Loading, Problem, SectionHeader, sectionPath, t, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { api, type ConnectInfo } from './api.ts';
import { ClientGuides } from './ClientGuides.tsx';
import { CopyText } from './parts.tsx';

export function Connect({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const info = useApi<ConnectInfo>(api(org.slug, 'connect'));
  const [picked, setPicked] = useState('');
  const portals = info.data?.portals ?? [];
  const open = portals.filter((p) => !p.problem);
  const chosen = portals.find((p) => p.id === picked) ?? open[0] ?? portals[0];
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={t('An AI app works as you: it sees what you see in a portal of {{org}}, and nothing more.', { org: org.name })} />
      {info.loading && !info.data && <Loading />}
      {info.error && <Problem error={info.error} retry={info.reload} />}
      {info.data && !chosen && <Empty>{t('You have no portals to connect yet.')}</Empty>}
      {chosen && (
        <>
          {info.data?.readOnly && <Alert severity="info">{t('{{org}} lets AI apps only read. They cannot change anything here.', { org: org.name })}</Alert>}
          <Card title={t('1. Choose a portal')}>
            <Stack spacing={1.5} sx={{ pt: 0.5 }}>
              <TextField select size="small" label={t('Portal')} value={chosen.id} onChange={(e) => setPicked(e.target.value)} helperText={chosen.summary} sx={{ maxWidth: 480 }}>
                {portals.map((p) => <MenuItem key={p.id} value={p.id}>{p.name}</MenuItem>)}
              </TextField>
              {chosen.problem
                ? <Alert severity="warning">{chosen.problem}</Alert>
                : <CopyText label={t('Address of {{portal}}', { portal: chosen.name })} text={chosen.url} />}
              <Typography variant="caption" color="text.secondary">{t('Each portal has its own address, and only the portals the app needs should be connected. To reach many portals with one connector, choose MCP and tick them all: the app then finds and runs their tools through MCP.')}</Typography>
            </Stack>
          </Card>
          <Card title={t('2. Add it to your AI app')}>
            <ClientGuides place={chosen} />
          </Card>
          <Card title={t('What happens next')}>
            <Stack spacing={0.75}>
              <Typography variant="body2">{t('When you press Allow, the app may only read, unless you also let it change data.')}</Typography>
              <Typography variant="body2">{t('Before it deletes something or takes another step that cannot be undone, it has to ask you in the chat.')}</Typography>
              <Typography variant="body2">
                {t('You can stop an app at any time.')}{' '}
                <Link component={RouterLink} to={sectionPath(org.slug, 'connections')}>{t('See connected apps')}</Link>
              </Typography>
            </Stack>
          </Card>
        </>
      )}
    </Stack>
  );
}
