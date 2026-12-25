/** Everything that happened with a company, contact or deal, day by day, with one chip per kind to look at only that. */
import { Empty, formatDateTime, StatusChip, usePortal } from '@dashapp/platform-ui';
import CallOutlined from '@mui/icons-material/CallOutlined';
import CampaignOutlined from '@mui/icons-material/CampaignOutlined';
import ChatOutlined from '@mui/icons-material/ChatOutlined';
import ConfirmationNumberOutlined from '@mui/icons-material/ConfirmationNumberOutlined';
import DescriptionOutlined from '@mui/icons-material/DescriptionOutlined';
import EmailOutlined from '@mui/icons-material/EmailOutlined';
import EventOutlined from '@mui/icons-material/EventOutlined';
import HandshakeOutlined from '@mui/icons-material/HandshakeOutlined';
import NotificationsOutlined from '@mui/icons-material/NotificationsOutlined';
import PersonAddAltOutlined from '@mui/icons-material/PersonAddAltOutlined';
import FolderOutlined from '@mui/icons-material/FolderOutlined';
import GavelOutlined from '@mui/icons-material/GavelOutlined';
import PaymentsOutlined from '@mui/icons-material/PaymentsOutlined';
import ReceiptLongOutlined from '@mui/icons-material/ReceiptLongOutlined';
import StickyNote2Outlined from '@mui/icons-material/StickyNote2Outlined';
import TaskAltOutlined from '@mui/icons-material/TaskAltOutlined';
import Box from '@mui/material/Box';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import type { Kind, Line } from './api.ts';

const KINDS: Record<Kind, [string, ReactNode]> = {
  note: ['Notes', <StickyNote2Outlined key="i" fontSize="small" />],
  task: ['Tasks', <TaskAltOutlined key="i" fontSize="small" />],
  call: ['Calls', <CallOutlined key="i" fontSize="small" />],
  meeting: ['Meetings', <EventOutlined key="i" fontSize="small" />],
  email: ['Emails', <EmailOutlined key="i" fontSize="small" />],
  deal: ['Deals', <HandshakeOutlined key="i" fontSize="small" />],
  lead: ['Leads', <PersonAddAltOutlined key="i" fontSize="small" />],
  reminder: ['Reminders', <NotificationsOutlined key="i" fontSize="small" />],
  campaign: ['Campaigns', <CampaignOutlined key="i" fontSize="small" />],
  form: ['Website forms', <DescriptionOutlined key="i" fontSize="small" />],
  chat: ['Website chats', <ChatOutlined key="i" fontSize="small" />],
  ticket: ['Support tickets', <ConfirmationNumberOutlined key="i" fontSize="small" />],
  invoice: ['Invoices', <ReceiptLongOutlined key="i" fontSize="small" />],
  payment: ['Payments', <PaymentsOutlined key="i" fontSize="small" />],
  refund: ['Refunds', <PaymentsOutlined key="i" fontSize="small" />],
  project: ['Projects', <FolderOutlined key="i" fontSize="small" />],
  contract: ['Contracts', <GavelOutlined key="i" fontSize="small" />],
  paper: ['Papers to sign', <GavelOutlined key="i" fontSize="small" />],
};

/** A link stands alone on its line, so it is high enough for a finger. */
const TAP = { display: 'inline-flex', alignItems: 'center', minHeight: 24 } as const;

/** An email's body can be HTML: the words of it. */
export const words = (html: string) => new DOMParser().parseFromString(html, 'text/html').body.textContent!.replace(/\s+/g, ' ').trim();

function Title({ line }: Readonly<{ line: Line }>) {
  const { org } = usePortal();
  if (!line.link) return <>{line.title}</>;
  return line.link.startsWith('/')
    ? <Link component={RouterLink} to={`/o/${org.slug}${line.link}`} sx={TAP}>{line.title}</Link>
    : <Link href={line.link} target="_blank" rel="noopener noreferrer" sx={TAP}>{line.title}</Link>;
}

export function Timeline({ lines, total }: Readonly<{ lines: Line[]; total: number }>) {
  const [only, setOnly] = useState<Kind | null>(null);
  const counts = new Map<Kind, number>();
  for (const l of lines) counts.set(l.kind, (counts.get(l.kind) ?? 0) + 1);
  const shown = only ? lines.filter((l) => l.kind === only) : lines;
  if (lines.length === 0) return <Empty>Nothing happened yet. Add a note, task, call or meeting.</Empty>;
  return (
    <Stack spacing={1.5}>
      <Stack direction="row" role="group" aria-label="Show" sx={{ gap: 0.75, flexWrap: 'wrap' }}>
        <Chip label={`Everything ${lines.length}`} color={only ? 'default' : 'primary'} aria-pressed={!only} onClick={() => setOnly(null)} />
        {[...counts].map(([kind, n]) => (
          <Chip key={kind} label={`${KINDS[kind][0]} ${n}`} color={only === kind ? 'primary' : 'default'} aria-pressed={only === kind} onClick={() => setOnly(only === kind ? null : kind)} />
        ))}
      </Stack>
      <Stack component="ol" aria-label="Timeline" spacing={0} sx={{ listStyle: 'none', p: 0, m: 0 }}>
        {shown.map((l) => (
          <Stack key={l.id} component="li" direction="row" spacing={1.5} sx={{ py: 1.25, borderBottom: 1, borderColor: 'divider', minWidth: 0 }}>
            <Box title={KINDS[l.kind][0]} sx={{ color: 'text.secondary', pt: 0.25 }}>{KINDS[l.kind][1]}</Box>
            <Box sx={{ minWidth: 0, flexGrow: 1 }}>
              <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
                <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}><Title line={l} /></Typography>
                {l.status && <StatusChip label={l.status.replace(/-/g, ' ')} />}
              </Stack>
              {l.detail && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{l.kind === 'email' ? words(l.detail) : l.detail}</Typography>}
              <Typography variant="caption" color="text.secondary">{[formatDateTime(l.at), l.by].filter(Boolean).join(' · ')}</Typography>
            </Box>
          </Stack>
        ))}
      </Stack>
      {total > lines.length && <Typography variant="body2" color="text.secondary">The newest {lines.length} of {total} are shown.</Typography>}
    </Stack>
  );
}
