/**
 * The lead page's read-only tabs: Overview (profile, location with a map, online presence, tracking, pipeline stage
 * and its history), Contacts (a card per contact with call and email), Social and Services.
 */
import { Card, EmailStatusBadge, Empty, formatDate, formatDateTime, KeyValues, StatusChip } from '@dashapp/platform-ui';
import CallOutlined from '@mui/icons-material/CallOutlined';
import EmailOutlined from '@mui/icons-material/EmailOutlined';
import Facebook from '@mui/icons-material/Facebook';
import Instagram from '@mui/icons-material/Instagram';
import LinkIcon from '@mui/icons-material/Link';
import LinkedIn from '@mui/icons-material/LinkedIn';
import Pinterest from '@mui/icons-material/Pinterest';
import Telegram from '@mui/icons-material/Telegram';
import XIcon from '@mui/icons-material/X';
import YouTube from '@mui/icons-material/YouTube';
import Box from '@mui/material/Box';
import Chip from '@mui/material/Chip';
import IconButton from '@mui/material/IconButton';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import type { Contact } from '../api.ts';
import type { LeadValues } from '../api.ts';
import { groupOn } from '../model.ts';
import type { LeadView } from './api.ts';

const join = (xs: readonly string[]) => xs.filter(Boolean).join(', ');
const num = (n: number | null | undefined) => (n === null || n === undefined ? '' : n.toLocaleString());

/** A link that opens in a new tab; bare domains get https://. */
export function ExternalLink({ href, children }: Readonly<{ href: string; children?: ReactNode }>) {
  const url = /^https?:\/\//i.test(href) ? href : `https://${href}`;
  return <Link href={url} target="_blank" rel="noopener noreferrer" sx={{ overflowWrap: 'anywhere' }}>{children ?? href}</Link>;
}

/** The address the map shows: the map link's place, else area and city. */
export function mapQuery(v: Pick<LeadValues, 'mapLink' | 'area' | 'city' | 'name'>): string {
  return [v.name, v.area, v.city].filter((x) => x && x.trim()).join(', ');
}

export function MapEmbed({ query }: Readonly<{ query: string }>) {
  const src = `https://www.google.com/maps?q=${encodeURIComponent(query)}&output=embed`;
  return (
    <Box sx={{ borderRadius: 1, overflow: 'hidden', border: 1, borderColor: 'divider', height: 220 }}>
      <iframe title={`Map of ${query}`} src={src} width="100%" height="220" style={{ border: 0 }} loading="lazy" referrerPolicy="no-referrer" />
    </Box>
  );
}

function profileRows(v: LeadValues, view: LeadView): Array<[string, ReactNode]> {
  const p = view.profile;
  const rows: Array<[string, ReactNode]> = [['Lead type', view.labels.leadType], ['Category', v.category], ['Company', v.company]];
  if (groupOn(view.groups, 'online', v)) rows.push(['Handle', p.handle], ['Platform', view.labels.platform]);
  if (groupOn(view.groups, 'creator', v)) {
    rows.push(
      ['Niches', join(p.niches)], ['Followers', num(p.followers)],
      ['Engagement', p.engagementRate === null ? '' : `${p.engagementRate}%`], ['Collaboration types', join(p.collaborationTypes)], ['Rate card', p.rateCard],
      ['Profile links', p.profileLinks.length ? <Stack>{p.profileLinks.map((l) => <ExternalLink key={l} href={l} />)}</Stack> : ''],
    );
  }
  if (groupOn(view.groups, 'community', v)) {
    rows.push(
      ['Community type', p.communityType], ['Members', num(p.members)], ['Meetup frequency', p.meetupFrequency],
      ['Community link', p.communityLink ? <ExternalLink href={p.communityLink} /> : ''], ['Interests', join(p.interests)], ['Partnership interests', join(p.partnershipInterests)],
    );
  }
  return rows;
}

export function OverviewTab({ view, values, onOpenUser }: Readonly<{ view: LeadView; values: LeadValues; onOpenUser: (email: string) => void }>) {
  const v = values;
  const query = mapQuery(v);
  const instagram = v.socialProfile;
  const stageName = (key: string) => view.stages.find((s) => s.key === key)?.name ?? key;
  const current = view.stages.find((s) => s.key === v.pipelineStage);
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 1.5 }}>
      <Card title="Profile"><KeyValues items={profileRows(v, view)} /></Card>
      <Card title="Location">
        <Stack spacing={1.5}>
          <KeyValues items={[['City', v.city], ['Area', v.area]]} />
          {v.mapLink || query ? (
            <>
              {query && <MapEmbed query={query} />}
              <ExternalLink href={v.mapLink || `https://www.google.com/maps/search/?api=1&query=${encodeURIComponent(query)}`}>Open in Google Maps</ExternalLink>
            </>
          ) : <Empty>No location yet.</Empty>}
        </Stack>
      </Card>
      <Card title="Online presence">
        <KeyValues
          columns={1}
          items={[
            ['Website', v.website ? <ExternalLink href={v.website} /> : ''],
            ['Instagram', instagram ? <ExternalLink href={instagram.startsWith('http') ? instagram : `https://instagram.com/${instagram.replace(/^@/, '')}`}>{instagram}</ExternalLink> : ''],
            ['Other links', view.profile.socialLinks.length ? <Stack>{view.profile.socialLinks.map((l) => <ExternalLink key={l.url} href={l.url}>{l.name || l.url}</ExternalLink>)}</Stack> : ''],
          ]}
        />
      </Card>
      <Card title="Lead tracking">
        <KeyValues
          items={[
            ['Source', view.labels.leadSource],
            ['Assigned to', view.assignee.email ? <Link component="button" type="button" onClick={() => onOpenUser(view.assignee.email)}>{view.assignee.name || view.assignee.email}</Link> : 'Unassigned'],
            ['Next follow-up', v.nextFollowUp ? formatDate(v.nextFollowUp) : ''],
            ['Value', v.value === null ? '' : v.value.toLocaleString()],
            ['Created', formatDateTime(view.lead.createdAt)],
            ['Updated', formatDateTime(view.lead.updatedAt)],
          ]}
        />
        {v.notes && <Typography variant="body2" sx={{ mt: 1.5, whiteSpace: 'pre-wrap' }}><strong>Notes: </strong>{v.notes}</Typography>}
      </Card>
      <Card title="Pipeline stage">
        <Stack spacing={1}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <StatusChip label={current?.name ?? (v.pipelineStage || 'No stage')} tone={current?.outcome === 'won' ? 'good' : current?.outcome === 'lost' ? 'bad' : 'info'} />
            {v.lostReason && <Typography variant="body2" color="text.secondary">Lost: {view.labels.lostReason}</Typography>}
          </Stack>
          {current?.exitCriteria && <Typography variant="body2" color="text.secondary">To move on: {current.exitCriteria}</Typography>}
          <Typography variant="caption" color="text.secondary">A lead only moves forward, with Change stage at the top of the page.</Typography>
        </Stack>
      </Card>
      <Card title="Stage history">
        {view.history.length === 0 ? <Empty>No stage changes yet.</Empty> : (
          <Stack component="ol" spacing={0.75} sx={{ m: 0, pl: 2.5 }}>
            {view.history.map((h) => (
              <Typography component="li" variant="body2" key={`${h.at}-${h.to}`}>
                {h.from ? `${stageName(h.from)} → ${stageName(h.to)}` : stageName(h.to)} · {formatDateTime(h.at)}{h.by ? ` · ${h.by}` : ''}{h.why ? ` · ${h.why}` : ''}
              </Typography>
            ))}
          </Stack>
        )}
      </Card>
    </Box>
  );
}

function Line({ label, value, badge }: Readonly<{ label: string; value: string; badge?: ReactNode }>) {
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'center', minWidth: 0 }}>
      <Typography variant="caption" color="text.secondary" sx={{ width: 72, flexShrink: 0 }}>{label}</Typography>
      <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{value || '—'}</Typography>
      {badge}
    </Stack>
  );
}

export function contactTitle(c: Contact, index: number): string {
  return c.name.trim() || (index === 0 ? 'Primary contact' : `Contact ${index + 1}`);
}

export function ContactsTab({ contacts, onCall, onEmail }: Readonly<{ contacts: readonly Contact[]; onCall: (c: Contact) => void; onEmail: (c: Contact) => void }>) {
  if (contacts.length === 0) return <Empty>No contacts on file yet.</Empty>;
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 1.5 }}>
      {contacts.map((c, i) => (
        <Card
          key={`${i}-${c.email}-${c.phone}`}
          title={contactTitle(c, i)}
          action={(
            <Stack direction="row">
              <Tooltip title={c.phone ? `Call ${c.phone}` : 'No number'}>
                <span><IconButton aria-label="call contact" size="small" disabled={!c.phone} onClick={() => onCall(c)}><CallOutlined fontSize="small" /></IconButton></span>
              </Tooltip>
              <Tooltip title={c.email ? `Email ${c.email}` : 'No email'}>
                <span><IconButton aria-label="email contact" size="small" disabled={!c.email} onClick={() => onEmail(c)}><EmailOutlined fontSize="small" /></IconButton></span>
              </Tooltip>
            </Stack>
          )}
        >
          <Stack spacing={0.75}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              {c.role && <Typography variant="body2" color="text.secondary">{c.role}</Typography>}
              {i === 0 && <Chip size="small" label="Primary" />}
            </Stack>
            <Line label="Phone" value={c.phone} />
            <Line label="WhatsApp" value={c.whatsapp} />
            <Line label="Email" value={c.email} badge={c.email ? <EmailStatusBadge email={c.email} /> : null} />
          </Stack>
        </Card>
      ))}
    </Box>
  );
}

/** The network of a link, by its name or address; null for any other site. */
export function networkOf(name: string, url: string): string | null {
  const t = `${name} ${url}`.toLowerCase();
  for (const [key, hints] of NETWORKS) if (hints.some((h) => t.includes(h))) return key;
  return null;
}
const NETWORKS: Array<[string, string[]]> = [
  ['instagram', ['instagram']], ['youtube', ['youtube', 'youtu.be']], ['facebook', ['facebook', 'fb.com']], ['linkedin', ['linkedin']],
  ['x', ['twitter', 'x.com']], ['pinterest', ['pinterest']], ['telegram', ['telegram', 't.me']],
];
const ICON: Record<string, ReactNode> = {
  instagram: <Instagram fontSize="small" />, youtube: <YouTube fontSize="small" />, facebook: <Facebook fontSize="small" />, linkedin: <LinkedIn fontSize="small" />,
  x: <XIcon fontSize="small" />, pinterest: <Pinterest fontSize="small" />, telegram: <Telegram fontSize="small" />,
};
const iconOf = (name: string, url: string) => ICON[networkOf(name, url) ?? ''] ?? <LinkIcon fontSize="small" />;

export function SocialTab({ view, values }: Readonly<{ view: LeadView; values: LeadValues }>) {
  const links = view.profile.socialLinks;
  const instagram = values.socialProfile;
  return (
    <Stack spacing={1.5}>
      <Typography variant="body2" color="text.secondary">View only. To change these, edit the lead and open its Social step.</Typography>
      {!instagram && links.length === 0 ? <Empty>No social channels added yet.</Empty> : (
        <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {instagram && (
            <Stack component="li" direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
              {iconOf('instagram', '')}
              <Typography variant="body2" sx={{ width: 120, fontWeight: 600 }}>Instagram</Typography>
              <ExternalLink href={instagram.startsWith('http') ? instagram : `https://instagram.com/${instagram.replace(/^@/, '')}`}>{instagram}</ExternalLink>
            </Stack>
          )}
          {links.map((l) => (
            <Stack component="li" direction="row" spacing={1.5} key={l.url} sx={{ alignItems: 'center' }}>
              {iconOf(l.name, l.url)}
              <Typography variant="body2" sx={{ width: 120, fontWeight: 600 }}>{l.name || 'Link'}</Typography>
              <ExternalLink href={l.url} />
            </Stack>
          ))}
        </Stack>
      )}
    </Stack>
  );
}

export function ServicesTab({ view }: Readonly<{ view: LeadView }>) {
  const list = view.profile.services;
  if (list.length === 0) return <Empty>No services yet. Add them on the lead form.</Empty>;
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr', lg: '1fr 1fr 1fr' }, gap: 1.5 }}>
      {list.map((s, i) => (
        <Card key={`${s.service}-${i}`} title={s.customName || s.service}>
          <Typography variant="body2" color={s.description ? 'text.primary' : 'text.secondary'}>{s.description || 'No description.'}</Typography>
        </Card>
      ))}
    </Box>
  );
}
