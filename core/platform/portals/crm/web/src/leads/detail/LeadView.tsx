/**
 * A lead's page (`/o/:org/leads/:id`): the hero (photo, name, status / priority / city / type / category chips, tags,
 * Call / WhatsApp / Email, Edit, the quality ring), stat tiles, and tabs in the URL: Overview, Quality, Contacts,
 * Social, Services, Custom Fields, Logos & Images, Reminders, Manual Logs, Campaigns, Communications, Social Chats,
 * Survey, Form Responses and Website. "Ask AI" opens the lead assistant in a drawer beside the page.
 */
import {
  ActionButton, DetailHero, DetailPage, EmailStatusProvider, formatDate, ScoreRing, StatTile, StatusChip,
  notifySuccess, ShiftingDrawer, useApi, usePortal, type TabItem,
} from '@dashapp/platform-ui';
import AutoAwesomeOutlined from '@mui/icons-material/AutoAwesomeOutlined';
import ArrowDropDown from '@mui/icons-material/ArrowDropDown';
import CallOutlined from '@mui/icons-material/CallOutlined';
import EastOutlined from '@mui/icons-material/EastOutlined';
import EditOutlined from '@mui/icons-material/EditOutlined';
import HandshakeOutlined from '@mui/icons-material/HandshakeOutlined';
import EmailOutlined from '@mui/icons-material/EmailOutlined';
import WhatsApp from '@mui/icons-material/WhatsApp';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import ButtonGroup from '@mui/material/ButtonGroup';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { LeadQualityTab } from '../../quality/LeadQualityTab.tsx';
import type { Contact } from '../api.ts';
import { useEmailStatusStore } from '../useEmailStatusStore.ts';
import { DynamicValuesView } from '../DynamicFields.tsx';
import { groupOn, valuesOf } from '../model.ts';
import { StageDialog } from '../StageDialog.tsx';
import { ConvertDialog } from '../../sales/ConvertDialog.tsx';
import { CampaignsTab, RemindersTab } from './ActivityTabs.tsx';
import { BookingsTab } from './BookingsTab.tsx';
import { KnownPeopleBox, knownLabel } from './KnownPeople.tsx';
import { MeetingsTab } from './MeetingsTab.tsx';
import { AskAiPanel, NewConversation } from './AskAi.tsx';
import { viewPath, waDigits, type LeadView as View } from './api.ts';
import { useCall } from './CallWindow.tsx';
import { CommsTab } from './CommsTab.tsx';
import { SmsButton } from '../../shared/Sms.tsx';
import { ComposeWindow, type ComposeTarget } from './ComposeWindow.tsx';
import { ManualLogsTab, UserDetailsDialog } from './ManualLogs.tsx';
import { NearbyTab } from './NearbyTab.tsx';
import { AiCallDialog, PhoneCallDialog } from './PhoneCalls.tsx';
import { MediaTab } from './MediaTab.tsx';
import { ContactsTab, mapQuery, OverviewTab, ServicesTab, SocialTab } from './ProfileTabs.tsx';
import { FormResponsesTab, SocialChatsTab } from './SocialTabs.tsx';
import { SurveysTab } from './SurveysTab.tsx';
import { WebsiteTab } from './WebsiteTab.tsx';
import { WhatsAppTab } from './WhatsAppTab.tsx';

/** The tabs, in order (email verification is another section's work). */
export function leadTabs(view: View): TabItem[] {
  return [
    { value: 'overview', label: 'Overview' },
    { value: 'quality', label: 'Quality' },
    { value: 'contacts', label: 'Contacts', count: view.counts.contacts },
    { value: 'social', label: 'Social', count: view.counts.social },
    ...(groupOn(view.groups, 'services', valuesOf(view.lead)) ? [{ value: 'services', label: 'Services', count: view.counts.services }] : []),
    { value: 'custom-fields', label: 'Custom Fields' },
    { value: 'media', label: 'Logos & Images', count: view.counts.media },
    { value: 'reminders', label: 'Reminders' },
    { value: 'manual-logs', label: 'Manual Logs', count: view.counts.notes },
    { value: 'campaigns', label: 'Campaigns' },
    { value: 'bookings', label: 'Bookings' },
    { value: 'meetings', label: 'Meetings', count: view.counts.meetings },
    { value: 'nearby', label: 'Nearby' },
    { value: 'communications', label: 'Communications', count: view.counts.communications },
    { value: 'whatsapp', label: 'WhatsApp', count: view.counts.whatsapp },
    { value: 'chats', label: 'Social Chats', count: view.counts.chats },
    { value: 'survey', label: 'Survey', count: view.counts.surveys },
    { value: 'external-surveys', label: 'Form Responses', count: view.counts.formResponses },
    { value: 'website', label: 'Website', count: view.counts.websitePages },
  ];
}

/** The first contact with a phone / WhatsApp / email. */
export function firstWith(contacts: readonly Contact[], key: 'phone' | 'whatsapp' | 'email'): Contact | null {
  return contacts.find((c) => c[key].trim() !== '') ?? null;
}

type CallPick = 'phone' | 'ai';

function CallButton({ phone, onCall, onPick }: Readonly<{ phone: string; onCall: () => void; onPick: (how: CallPick) => void }>) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const reason = phone ? null : 'No phone number on file';
  const group = (
    <ButtonGroup variant="outlined" color="inherit" disabled={Boolean(reason)} aria-label="Call">
      <Button startIcon={<CallOutlined />} onClick={onCall}>Call</Button>
      <Button size="small" aria-label="More call options" aria-haspopup="menu" onClick={(e) => setAnchor(e.currentTarget)}><ArrowDropDown /></Button>
    </ButtonGroup>
  );
  return (
    <>
      <Tooltip title={reason ?? `Call ${phone}`}><span>{group}</span></Tooltip>
      <Menu open={Boolean(anchor)} anchorEl={anchor} onClose={() => setAnchor(null)}>
        <MenuItem onClick={() => { setAnchor(null); onCall(); }}>Call</MenuItem>
        <MenuItem onClick={() => { setAnchor(null); onPick('phone'); }}>Call on my phone</MenuItem>
        <MenuItem onClick={() => { setAnchor(null); onPick('ai'); }}>AI Call</MenuItem>
      </Menu>
    </>
  );
}

export function LeadView({ id, sectionPath, onEdit }: Readonly<{ id: string; sectionPath: string; onEdit: () => void }>) {
  const { org } = usePortal();
  const data = useApi<View>(viewPath(org.slug, id));
  const call = useCall();
  const [, setParams] = useSearchParams();
  const [compose, setCompose] = useState<ComposeTarget | null>(null);
  const [user, setUser] = useState<string | null>(null);
  const [sent, setSent] = useState(0);
  const [asking, setAsking] = useState(false);
  const [calling, setCalling] = useState<CallPick | null>(null);
  const [moving, setMoving] = useState(false);
  const [converting, setConverting] = useState(false);
  const [aiKey, setAiKey] = useState(0);
  const [remindersKey, setRemindersKey] = useState(0);
  const store = useEmailStatusStore(org.slug);

  const view = data.data;
  const values = view ? valuesOf(view.lead) : null;
  const contacts = view?.contacts ?? [];
  const phone = firstWith(contacts, 'phone');
  const whatsapp = contacts.find((c) => waDigits(c.whatsapp || c.phone)) ?? null;
  const email = firstWith(contacts, 'email');
  const name = values?.name || 'Lead';
  const numbers = contacts.map((c) => c.phone).filter(Boolean);

  const callContact = (c: Contact) => call.open({ leadId: id, leadName: name, to: c.phone, contactName: c.name, numbers });
  const emailContact = (c: Contact) => setCompose({ leadId: id, leadName: name, to: c.email, contactName: c.name });
  const openTab = (tab: string) => setParams((p) => { const n = new URLSearchParams(p); n.set('selectedtab', tab); return n; });
  const reload = () => { data.reload(); setSent((s) => s + 1); };

  const hero = view && values ? (
    <DetailHero
      title={name}
      avatar={view.photoUrl}
      subtitle={values.company || undefined}
      chips={(
        <>
          {values.pipelineStage && <StatusChip label={view.stages.find((s) => s.key === values.pipelineStage)?.name ?? values.pipelineStage} tone="info" />}
          {values.priority && <StatusChip label={view.labels.priority} tone={values.priority === 'high' ? 'warn' : 'neutral'} />}
          {values.city && <StatusChip label={values.city} />}
          {view.labels.leadType && <StatusChip label={view.labels.leadType} />}
          {values.category && <StatusChip label={values.category} />}
          {values.doNotContact && <StatusChip label="Do not contact" tone="bad" />}
          {view.known?.items[0] && <StatusChip label={knownLabel(view.known.items[0])} tone="good" />}
        </>
      )}
      tags={values.tags.map((t) => t.replace(/^#/, ''))}
      actions={(
        <>
          <CallButton phone={values.doNotContact ? '' : phone?.phone ?? ''} onCall={() => phone && callContact(phone)} onPick={setCalling} />
          <ActionButton
            label="WhatsApp"
            icon={<WhatsApp />}
            href={whatsapp ? `https://wa.me/${waDigits(whatsapp.whatsapp || whatsapp.phone)}` : undefined}
            disabledReason={whatsapp ? null : 'No WhatsApp number on file'}
          />
          <ActionButton
            label="Email"
            icon={<EmailOutlined />}
            onClick={() => email && emailContact(email)}
            disabledReason={values.doNotContact ? 'This lead asked not to be contacted.' : email ? null : 'No email on file'}
          />
          <SmsButton module="leads" id={id} name={name} numbers={[...new Set(numbers)]} reason={values.doNotContact ? 'This lead asked not to be contacted.' : null} onSent={reload} />
          <ActionButton label="Ask AI" icon={<AutoAwesomeOutlined />} onClick={() => setAsking(true)} />
          <ActionButton
            label="Change stage"
            icon={<EastOutlined />}
            onClick={() => setMoving(true)}
            disabledReason={view.stages.some((s) => s.allowed && s.key !== values.pipelineStage) ? null : 'This lead is in its last stage.'}
          />
          <ActionButton label="Convert" icon={<HandshakeOutlined />} onClick={() => setConverting(true)} />
          <ActionButton label="Edit" icon={<EditOutlined />} onClick={onEdit} variant="contained" />
        </>
      )}
      aside={(
        <ButtonBase onClick={() => openTab('quality')} title="Open the quality tab" sx={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 0.5, borderRadius: 1 }}>
          <ScoreRing score={view.quality?.score ?? null} max={view.quality?.maxScore ?? 100} size={72} label="Quality score" />
          <Typography variant="caption" color="text.secondary">{view.quality?.classificationLabel ?? 'Not scored'}</Typography>
        </ButtonBase>
      )}
      stats={(
        <>
          {groupOn(view.groups, 'creator', values) && (
            <>
              <StatTile label="Followers" value={view.profile.followers === null ? '—' : view.profile.followers.toLocaleString()} hint={view.labels.platform || 'Platform not set'} />
              <StatTile label="Collaboration types" value={view.profile.collaborationTypes.length} hint={view.profile.collaborationTypes.slice(0, 2).join(', ') || 'None selected'} />
            </>
          )}
          {groupOn(view.groups, 'community', values) && (
            <>
              <StatTile label="Members" value={view.profile.members === null ? '—' : view.profile.members.toLocaleString()} hint={view.profile.communityType || undefined} />
              <StatTile label="Meetup frequency" value={view.profile.meetupFrequency || '—'} hint={view.profile.interests.slice(0, 2).join(', ') || 'No interests added'} />
            </>
          )}
          {!groupOn(view.groups, 'creator', values) && !groupOn(view.groups, 'community', values) && (
            <>
              <StatTile label="Contacts" value={view.counts.contacts} hint={phone?.phone || email?.email || 'No contact details'} />
              {groupOn(view.groups, 'services', values) && <StatTile label="Services" value={view.counts.services} hint={view.profile.services.slice(0, 2).map((s) => s.customName || s.service).join(', ') || 'None added'} />}
            </>
          )}
          <StatTile label="Next follow-up" value={values.nextFollowUp ? formatDate(values.nextFollowUp) : '—'} hint={view.assignee.email ? `Assigned to ${view.assignee.name || view.assignee.email}` : 'Unassigned'} />
        </>
      )}
    />
  ) : null;

  const renderTab = (tab: string) => {
    const v = view!;
    const vals = values!;
    switch (tab) {
      case 'quality': return <LeadQualityTab org={org.slug} leadId={id} />;
      case 'contacts': return <ContactsTab contacts={contacts} onCall={callContact} onEmail={emailContact} />;
      case 'social': return <SocialTab view={v} values={vals} />;
      case 'services': return <ServicesTab view={v} />;
      case 'custom-fields':
        return (
          <Stack spacing={1}>
            <Typography variant="body2" color="text.secondary">Your own fields, from Settings › Dynamic fields.</Typography>
            <DynamicValuesView fields={v.fields} values={v.customValues} />
          </Stack>
        );
      case 'media': return <MediaTab leadId={id} />;
      case 'reminders': return <RemindersTab key={remindersKey} leadId={id} />;
      case 'chats': return <SocialChatsTab leadId={id} />;
      case 'survey': return <SurveysTab leadId={id} />;
      case 'external-surveys': return <FormResponsesTab leadId={id} />;
      case 'website': return <WebsiteTab leadId={id} mapQuery={mapQuery(vals)} onChanged={data.reload} />;
      case 'manual-logs': return <ManualLogsTab leadId={id} onOpenUser={setUser} onChanged={data.reload} />;
      case 'campaigns': return <CampaignsTab leadId={id} />;
      case 'bookings': return <BookingsTab leadId={id} />;
      case 'meetings': return <MeetingsTab leadId={id} leadName={name} onChanged={data.reload} />;
      case 'nearby': return <NearbyTab leadId={id} />;
      case 'communications': return <CommsTab leadId={id} refreshKey={sent} />;
      case 'whatsapp': return <WhatsAppTab leadId={id} />;
      default: return (
        <Stack spacing={2}>
          <KnownPeopleBox leadId={id} known={v.known} onChanged={data.reload} />
          <OverviewTab view={v} values={vals} onOpenUser={setUser} />
        </Stack>
      );
    }
  };

  return (
    <EmailStatusProvider store={store}>
      <ShiftingDrawer
        open={asking}
        onClose={() => setAsking(false)}
        title={`About ${name}`}
        subtitle="Ask AI"
        actions={<NewConversation leadId={id} onCleared={() => setAiKey((k) => k + 1)} />}
        panel={asking ? (
          <AskAiPanel
            key={aiKey}
            leadId={id}
            leadName={name}
            onEmailDraft={(d) => setCompose({ leadId: id, leadName: name, to: d.to || email?.email || '', subject: d.subject, body: d.body })}
            onChanged={() => setRemindersKey((k) => k + 1)}
          />
        ) : null}
      >
      <DetailPage
        backTo={sectionPath}
        backLabel="Back to leads"
        hero={hero}
        tabs={view ? leadTabs(view) : []}
        tabsLabel="Lead sections"
        defaultTab="overview"
        renderTab={renderTab}
        loading={data.loading && !view}
        error={view ? null : data.error}
        onRetry={data.reload}
      />
      </ShiftingDrawer>
      {converting && <ConvertDialog lead={id} onClose={() => setConverting(false)} onDone={() => setConverting(false)} />}
      {moving && view && values && (
        <StageDialog
          lead={{ id, name, version: view.lead.version }}
          current={values.pipelineStage}
          stages={view.stages}
          onClose={() => setMoving(false)}
          onMoved={data.reload}
        />
      )}
      {compose && <ComposeWindow target={compose} onClose={() => setCompose(null)} onSent={reload} />}
      {user && <UserDetailsDialog email={user} onClose={() => setUser(null)} />}
      {calling === 'phone' && phone && (
        <PhoneCallDialog
          target={{ leadId: id, leadName: name, to: phone.phone, contactName: phone.name }}
          onClose={() => setCalling(null)}
          onLogged={() => { setCalling(null); notifySuccess('Call saved on the timeline'); reload(); }}
        />
      )}
      {calling === 'ai' && phone && (
        <AiCallDialog
          target={{ leadId: id, leadName: name, to: phone.phone, contactName: phone.name }}
          onClose={() => setCalling(null)}
          onStarted={() => { setCalling(null); notifySuccess('AI call started'); reload(); }}
        />
      )}
    </EmailStatusProvider>
  );
}
