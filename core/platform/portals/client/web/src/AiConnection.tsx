/** The address of each portal for an AI app (MCP), which of them the person may connect, why another is closed, and how to connect. */
import { Card, Loading, notifyError, notifySuccess, orgApi, Problem, SectionHeader, StatusChip, t, tn, useApi, usePortal, msg } from '@dashapp/platform-ui';
import ContentCopyOutlined from '@mui/icons-material/ContentCopyOutlined';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';

export type AiPortal = {
  id: string; name: string; summary: string; url: string;
  /** Why it is closed: AI apps are off, off in this portal, for owners and admins only, or the person has no access. */
  closed: 'off' | 'portal' | 'role' | 'access' | null; why: string | null;
  /** Tools the organization switched off there. */
  toolsOff: number;
};
export type AiPage = { portals: AiPortal[]; readOnly: boolean; perHour: number; everyone: boolean; guide: string; desk: string };

const CLOSED = { off: msg('AI apps are off'), portal: msg('Off in this portal'), role: msg('Owners and admins only'), access: msg('No access') } as const;
const STEPS = [
  msg('Copy the address of the portal you need.'),
  msg('Claude: open Settings, then Connectors, and choose “Add custom connector”. ChatGPT: open Settings, then the page for apps and connectors, and create a connector. Other apps: add a remote MCP server over HTTP.'),
  msg('Paste the address and press Connect. You sign in to DashApp, choose this organization and press Allow.'),
  msg('Ask in a chat, for example: “Who am I here, and what may you do?”.'),
];

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    notifySuccess(t('The address is copied.'));
  } catch {
    notifyError(t('Could not copy. Select the address and copy it yourself.'));
  }
}

function One({ p }: Readonly<{ p: AiPortal }>) {
  return (
    <Stack component="li" spacing={0.5} sx={{ py: 1.5, borderTop: 1, borderColor: 'divider', minWidth: 0 }}>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Typography variant="h3">{p.name}</Typography>
        <StatusChip label={p.closed ? t(CLOSED[p.closed]) : t('Open')} tone={p.closed ? 'neutral' : 'good'} />
      </Stack>
      {p.closed ? <Typography variant="body2" color="text.secondary">{p.why}</Typography> : (
        <>
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
            <Typography component="code" variant="body2" sx={{ fontFamily: 'monospace', overflowWrap: 'anywhere' }}>{p.url}</Typography>
            <Button color="inherit" startIcon={<ContentCopyOutlined />} aria-label={t('Copy the address of {{portal}}', { portal: p.name })} onClick={() => void copy(p.url)}>{t('Copy')}</Button>
          </Stack>
          {p.toolsOff > 0 && <Typography variant="body2" color="text.secondary">{tn(p.toolsOff, '{{count}} tool is switched off here.', '{{count}} tools are switched off here.')}</Typography>}
        </>
      )}
    </Stack>
  );
}

const list = { m: 0, p: 0, listStyle: 'none' } as const;

export function AiConnection({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<AiPage>(`${orgApi(org.slug)}/client/ai`);
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  const open = data.portals.filter((p) => !p.closed);
  const closed = data.portals.filter((p) => p.closed);
  // One reason for everybody is said once, not at each portal.
  const off = closed.find((p) => p.closed === 'off');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={t('An AI app such as Claude or ChatGPT works as you: it sees what you see in a portal of {{org}}, and nothing more.', { org: org.name })} />
      {off ? <Alert severity="warning">{off.why}</Alert> : (
        <>
          {data.readOnly && <Alert severity="info">{t('AI apps may only read here. They cannot change anything.')}</Alert>}
          <Card title={t('Portals you can connect')}>
            {open.length === 0 && <Typography variant="body2">{t('None is open for you at the moment. Below you see why.')}</Typography>}
            <Box component="ul" aria-label={t('Portals you can connect')} sx={list}>{open.map((p) => <One key={p.id} p={p} />)}</Box>
          </Card>
          {open.length > 0 && (
            <Card title={t('How to connect')}>
              <Box component="ol" sx={{ m: 0, pl: 2.5, '& li': { mb: 0.75 } }}>{STEPS.map((s) => <Typography key={s} component="li" variant="body2">{t(s)}</Typography>)}</Box>
              <Typography variant="body2" sx={{ mt: 1 }}>{t('An app may ask up to {{n}} times an hour in each portal. You can stop it at any time in the MCP portal.', { n: String(data.perHour) })}</Typography>
              <Stack direction="row" sx={{ gap: 2, flexWrap: 'wrap', mt: 1 }}>
                <Link href={data.guide} target="_blank" rel="noopener noreferrer">{t('Steps for every AI app')}</Link>
                <Link href={data.desk} target="_blank" rel="noopener noreferrer">{t('Connected apps')}</Link>
              </Stack>
            </Card>
          )}
          {closed.length > 0 && (
            <Card title={t('Closed for you')}>
              <Box component="ul" aria-label={t('Closed for you')} sx={list}>{closed.map((p) => <One key={p.id} p={p} />)}</Box>
            </Card>
          )}
        </>
      )}
    </Stack>
  );
}
