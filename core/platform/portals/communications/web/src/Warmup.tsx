/**
 * Email warm-up: a pool of mailboxes that send each other short, different mails and answer some of them, so the
 * mailboxes build a good name with mail providers before they carry real mail. Owners and admins only.
 */
import { canManage, SectionHeader, UrlTabs, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import { WarmupDashboard } from './WarmupDashboard.tsx';
import { WarmupDomains } from './WarmupDomains.tsx';
import { WarmupLog } from './WarmupLog.tsx';
import { WarmupMailboxes } from './WarmupMailboxes.tsx';
import { WarmupPlan } from './WarmupPlan.tsx';

const ABOUT = 'Mailboxes send each other natural mails and answer some of them, a little more each day, so providers learn to trust them.';

export function Warmup({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  if (!canManage(session, org)) {
    return (
      <Stack spacing={2}>
        <SectionHeader title={title} description={ABOUT} />
        <Alert severity="info">Only owners and admins of the organization can use the warm-up.</Alert>
      </Stack>
    );
  }
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={ABOUT} />
      <UrlTabs
        label="Warm-up parts"
        items={[
          { value: 'dashboard', label: 'Dashboard', content: <WarmupDashboard /> },
          { value: 'mailboxes', label: 'Mailboxes', content: <WarmupMailboxes /> },
          { value: 'log', label: 'Log', content: <WarmupLog /> },
          { value: 'domains', label: 'Domains', content: <WarmupDomains /> },
          { value: 'plan', label: 'Plan', content: <WarmupPlan /> },
        ]}
      />
    </Stack>
  );
}
