/**
 * The WhatsApp templates as the provider has them, sent here by Integrations: the approval of each, why one was
 * refused, what it looks like, a way to write a message with an approved one, and deleting one at the provider.
 */
import { canManage, Card, errorMessage, formatDateTime, notifySuccess, SectionHeader, sectionPath, StatusChip, useApi, useConfirm, usePortal, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { categoryLabel, count, Empty, Loading, Problem } from './common.tsx';
import { cataloguePath, type Catalogue, type ProviderTemplate } from './deskApi.ts';
import { deleteAtProvider } from './whatsappApi.ts';
import { WhatsappBubble } from './WhatsappBubble.tsx';

const STATUS: Array<[string, string, Tone]> = [
  ['approved', 'Approved', 'good'],
  ['pending', 'Waiting', 'info'],
  ['rejected', 'Rejected', 'bad'],
  ['paused', 'Paused', 'warn'],
  ['disabled', 'Disabled', 'neutral'],
  ['other', 'Other', 'neutral'],
];

function Template({ t, onDeleted }: Readonly<{ t: ProviderTemplate; onDeleted: () => void }>) {
  const { org, session } = usePortal();
  const confirm = useConfirm();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const remove = async () => {
    const message = 'It is deleted at WhatsApp, so no message can use it any more. WhatsApp may refuse the same name for some weeks.';
    if (!(await confirm({ title: `Delete ${t.name} at the provider?`, message, destructive: true, confirmLabel: 'Delete' }))) return;
    setBusy(true);
    setProblem(null);
    try {
      await deleteAtProvider(org.slug, t.id);
      notifySuccess(`${t.name} is deleted.`);
      onDeleted();
    } catch (e) {
      setProblem(errorMessage(e));
    }
    setBusy(false);
  };
  const [, label, tone] = STATUS.find(([id]) => id === t.status) ?? STATUS.at(-1)!;
  return (
    <Card title={t.name} action={<StatusChip label={label} tone={tone} />}>
      <Stack spacing={1.5}>
        <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>
          {[t.language, categoryLabel(t.category), t.connection || t.provider].filter(Boolean).join(' · ')}
        </Typography>
        {t.reason && <Alert severity={t.status === 'rejected' ? 'error' : 'info'}>{t.reason}</Alert>}
        <WhatsappBubble body={t.body} header={{ kind: t.header || 'none', text: t.headerText, url: '' }} footer={t.footer} buttons={t.buttons} />
        <Typography variant="caption" color="text.secondary">
          {t.variables.length ? `Needs ${t.variables.join(', ')}` : 'Needs no values'} · Changed {formatDateTime(t.updatedAt)}
        </Typography>
        {problem && <Alert severity="error">{problem}</Alert>}
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          {t.status === 'approved' && (
            <Button component={RouterLink} to={`${sectionPath(org.slug, 'compose')}?approved=${encodeURIComponent(t.id)}`} variant="outlined" aria-label={`Write with this: ${t.name}`}>
              Write with this
            </Button>
          )}
          {canManage(session, org) && <Button color="error" onClick={() => void remove()} disabled={busy} aria-label={`Delete: ${t.name}`}>Delete</Button>}
        </Stack>
      </Stack>
    </Card>
  );
}

export function ProviderTemplates({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [status, setStatus] = useState('');
  const [search, setSearch] = useState('');
  const { data, error, reload } = useApi<Catalogue>(cataloguePath(org.slug, status, search.trim()));
  const counts = data?.counts ?? {};
  const total = Object.values(counts).reduce((a, b) => a + b, 0);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="The WhatsApp templates your provider knows. They change here by themselves when the provider approves, refuses or pauses one." />
      <Tabs value={status} onChange={(_, v: string) => setStatus(v)} variant="scrollable" allowScrollButtonsMobile aria-label="Approval">
        <Tab value="" label={`All (${count(total)})`} />
        {STATUS.map(([id, label]) => <Tab key={id} value={id} label={`${label} (${count(counts[id] ?? 0)})`} />)}
      </Tabs>
      <TextField size="small" type="search" label="Search in name and text" value={search} onChange={(e) => setSearch(e.target.value)} sx={{ maxWidth: 360 }} />
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && data.items.length === 0 && (
        <Empty>{status || search ? 'No template matches.' : 'No templates yet. They arrive when a WhatsApp connection in the Integrations portal reads them from the provider.'}</Empty>
      )}
      {data && (
        <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 320px), 1fr))', gap: 2, alignItems: 'start' }}>
          {data.items.map((t) => <Template key={t.id} t={t} onDeleted={reload} />)}
        </Box>
      )}
    </Stack>
  );
}
