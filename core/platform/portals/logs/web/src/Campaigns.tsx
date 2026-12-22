/**
 * Campaign logs: every campaign of the Marketing and CRM portals with how many people it reached, and for one campaign
 * the log of each person it was sent to. Filled by the portals' events, so nobody writes these by hand.
 */
import { displayValue, formatValue, SectionHeader, Stat, usePortal, type ColumnFilter, type PortalRecord } from '@dashapp/platform-ui';
import ArrowBack from '@mui/icons-material/ArrowBack';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { str } from './api.ts';
import { LogsTable } from './LogsTable.tsx';

const CAMPAIGN_TABS = { field: 'origin', all: 'All campaigns' };
const CAMPAIGN_COLUMNS = ['name', 'origin', 'channel', 'status', 'recipients', 'sent', 'delivered', 'failed', 'startedAt'];
const PERSON_COLUMNS = ['summary', 'channel', 'recipient', 'status', 'sentAt'];
const EVERY_PERSON_COLUMNS = ['summary', 'campaignName', 'channel', 'recipient', 'status', 'sentAt'];
const PERSON_TABS = { field: 'status', all: 'All' };

/** The counts of a campaign, in the order a person asks about them; the ones nobody reached yet stay out. */
const COUNTS: Array<[key: string, always: boolean]> = [
  ['recipients', true], ['queued', false], ['sent', true], ['delivered', true], ['read', false], ['failed', true],
  ['skipped', false], ['opened', false], ['clicked', false], ['unsubscribed', false], ['replied', false], ['optedOut', false],
];

function Counts({ campaign }: Readonly<{ campaign: PortalRecord }>) {
  const { definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'campaign-logs')!;
  const shown = COUNTS.filter(([key, always]) => always || Number(campaign.values[key] ?? 0) > 0);
  return (
    <Box role="group" aria-label="What became of the campaign" sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(130px, 1fr))', gap: 1.5 }}>
      {shown.map(([key]) => (
        <Stat key={key} label={module.fields.find((f) => f.key === key)!.label} value={formatValue(Number(campaign.values[key] ?? 0), 'number')} />
      ))}
    </Box>
  );
}

function OneCampaign({ campaign, onBack }: Readonly<{ campaign: PortalRecord; onBack: () => void }>) {
  const { definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'campaign-recipient-logs')!;
  const fields = definition.modules.find((m) => m.id === 'campaign-logs')!.fields;
  const said = (key: string) => displayValue(fields.find((f) => f.key === key)!, campaign.values[key]);
  const pinned: ColumnFilter[] = [{ field: 'campaign', op: 'eq', value: str(campaign.values.key) }];
  return (
    <Stack spacing={2}>
      <Button startIcon={<ArrowBack />} onClick={onBack} sx={{ alignSelf: 'flex-start' }}>Back to the campaigns</Button>
      <SectionHeader
        title={str(campaign.values.name)}
        description={`${said('origin')} · ${said('status')}`}
      />
      <Counts campaign={campaign} />
      <LogsTable module={module} pinned={pinned} columns={PERSON_COLUMNS} empty="Nobody was written to yet. Each person appears here as the campaign reaches them." />
    </Stack>
  );
}

export function CampaignLogs({ title }: Readonly<{ title: string }>) {
  const { definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'campaign-logs')!;
  const [open, setOpen] = useState<PortalRecord | null>(null);
  if (open) return <OneCampaign campaign={open} onBack={() => setOpen(null)} />;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={module.description} />
      <LogsTable module={module} tabs={CAMPAIGN_TABS} columns={CAMPAIGN_COLUMNS} onOpen={setOpen} empty="No campaigns logged yet. They appear here as Marketing and CRM send them." />
    </Stack>
  );
}

/** Every person of every campaign, one list: who was written to, by which campaign, and how far it got. */
export function CampaignRecipients({ title }: Readonly<{ title: string }>) {
  const { definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'campaign-recipient-logs')!;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={module.description} />
      <LogsTable module={module} tabs={PERSON_TABS} columns={EVERY_PERSON_COLUMNS} empty="Nobody was written to yet. Each person appears here as a campaign reaches them." />
    </Stack>
  );
}
