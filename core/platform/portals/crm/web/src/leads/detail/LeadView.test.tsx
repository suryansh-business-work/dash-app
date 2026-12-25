import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { cleanup, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, pick, stages, usualGroups } from '../../fixtures.ts';
import { LeadsPage } from '../LeadsPage.tsx';
import { CallProvider } from './CallWindow.tsx';
import { byDay, clock, commsQuery, inRange, seedValue, textToHtml, waDigits, type CommLog, type LeadView } from './api.ts';
import { costText } from './CommsTab.tsx';
import { firstWith, leadTabs } from './LeadView.tsx';
import { dayLabel } from './ManualLogs.tsx';
import { known, meeting, meetings, person } from './meetingsFixtures.ts';
import { contactTitle, mapQuery, networkOf } from './ProfileTabs.tsx';

// The call window keeps the call being set up in sessionStorage; start each test without one.
afterEach(() => sessionStorage.clear());

vi.setConfig({ testTimeout: 30_000 });

const BASE = '/o/acme/leads';
const M = '/api/o/acme/m';

const profile = {
  handle: '@blue', followers: 12000, engagementRate: 4.5, niches: ['Food'], profileLinks: ['https://blue.in/me'], collaborationTypes: ['Paid', 'Barter', 'Event'],
  rateCard: '5k a reel', communityType: '', members: null, meetupFrequency: '', communityLink: '', interests: [], partnershipInterests: [],
  socialLinks: [{ name: 'YouTube', url: 'https://youtube.com/blue' }], services: [{ service: 'Catering', customName: '', description: 'Lunch boxes' }, { service: 'Other', customName: 'Pop-ups', description: '' }],
};

function view(over: Partial<LeadView> = {}, values: Record<string, unknown> = {}): LeadView {
  return {
    lead: record({
      name: 'Blue Cafe', company: 'Blue Cafe Pvt', leadType: 'creator', category: 'Cafe', city: 'Pune', area: 'Baner', pipelineStage: 'new', priority: 'high',
      tags: ['food', 'pune'], website: 'blue.in', socialProfile: '@bluecafe', nextFollowUp: '2026-12-20', notes: 'Met at the fair',
      contacts: JSON.stringify([{ name: 'Asha', role: 'Owner', phone: '+91 98765 43210', whatsapp: '+91 98765 43210', email: 'asha@blue.in' }, { name: '', role: '', phone: '', whatsapp: '', email: 'team@blue.in' }]),
      ...values,
    }, { id: 'l1', version: 3 }),
    contacts: [
      { name: 'Asha', role: 'Owner', phone: '+91 98765 43210', whatsapp: '+91 98765 43210', email: 'asha@blue.in' },
      { name: '', role: '', phone: '', whatsapp: '', email: 'team@blue.in' },
    ],
    profile,
    customValues: { seats: 40 },
    groups: usualGroups, fields: [{ key: 'seats', label: 'Seats', kind: 'number', options: [], optionList: '', multi: false, placeholder: '', defaultValue: '', hint: '', leadTypes: [], required: false, active: true }],
    stages: stages.map((s) => ({ ...s, allowed: true })),
    assignee: { email: 'sam@acme.com', name: 'Sam' },
    labels: { leadType: 'Creator', priority: 'High', leadSource: 'Website', platform: 'Instagram', lostReason: '' },
    photoUrl: null,
    quality: { score: 72, maxScore: 100, classification: 'warm', classificationLabel: 'Warm', qualification: 'qualified', verification: 'verified', failedGates: [], factors: [] },
    emailStatuses: {},
    history: [{ from: '', to: 'new', at: '2026-12-01T10:00:00Z', by: 'sam@acme.com' }],
    variables: { name: 'Blue Cafe', email: 'asha@blue.in', city: 'Pune' },
    counts: { contacts: 2, social: 2, services: 2, notes: 1, communications: 2 },
    ...over,
  };
}

const log = (over: Partial<CommLog> = {}): CommLog => ({
  id: 'c1', type: 'EMAIL', direction: 'OUTBOUND', lead: 'l1', providerName: 'Default email connection', contactName: 'Asha', contactValue: 'asha@blue.in', subject: 'Hello', body: '<p>Hi</p>',
  status: 'SENT', errorMessage: '', record: 'm1', recordingUrl: '', transcript: '', transcriptStatus: 'NONE', transcriptSegments: [],
  summary: { status: 'NONE', text: '', keyPoints: [], sentiment: null, outcome: '', followUps: [], reminderId: null, error: '', generatedAt: null },
  fromNumber: null, callProvider: null, costAmount: null, costCurrency: null, billedSeconds: null, hangupCause: null, muted: false, onHold: false, ended: false, live: false,
  createdBy: 'sam@acme.com', createdAt: '2026-12-10T10:00:00Z', updatedAt: '2026-12-10T10:00:00Z', ...over,
});

const callLog = (over: Partial<CommLog> = {}) => log({ id: 'k1', type: 'CALL', contactValue: '+91 98765 43210', subject: '', providerName: 'Integrations', callProvider: 'DEFAULT', status: 'COMPLETED', ...over });

function base(extra: Record<string, unknown> = {}) {
  return mockApi({
    [`GET ${CRM}/leads/l1/view`]: view(),
    [`GET ${CRM}/calls/active`]: { call: null },
    [`POST ${CRM}/email-statuses`]: { statuses: { 'asha@blue.in': { status: 'verified' } } },
    ...extra,
  });
}

const open = (tab = '') => renderPage(<CallProvider><LeadsPage title="Leads" /></CallProvider>, { session: member, definition, path: `${BASE}/l1${tab ? `?selectedtab=${tab}` : ''}` });

afterEach(() => vi.useRealTimers());

describe('lead page helpers', () => {
  it('works out links, values and groups', () => {
    expect(waDigits('+91 98765 43210')).toBe('919876543210');
    expect(waDigits('12')).toBe('');
    expect(textToHtml('a < b\nnext')).toBe('a &lt; b<br/>next');
    expect(seedValue('city', { city: 'Pune' }, {})).toBe('Pune');
    expect(seedValue('promo', {}, { promo: 'X10' })).toBe('X10');
    expect(seedValue('owner_name', { name: 'Blue' }, {})).toBe('Blue');
    expect(seedValue('reply_email', { email: 'a@b.in' }, {})).toBe('a@b.in');
    expect(seedValue('other', {}, {})).toBe('');
    expect(clock(65)).toBe('1:05');
    expect(clock(3725)).toBe('1:02:05');
    expect(commsQuery({ lead: 'l1', type: 'CALL', search: ' hi ' })).toBe('?lead=l1&type=CALL&search=hi&limit=50');
    const now = new Date('2026-12-13T12:00:00');
    expect(inRange('2026-12-13T08:00:00', 'today', now)).toBe(true);
    expect(inRange('2026-12-01T08:00:00', '7d', now)).toBe(false);
    expect(inRange('2026-12-01T08:00:00', '30d', now)).toBe(true);
    expect(inRange('2020-01-01T08:00:00', 'all', now)).toBe(true);
    const groups = byDay([{ createdAt: '2026-12-13T10:00:00' }, { createdAt: '2026-12-13T09:00:00' }, { createdAt: '2026-12-12T09:00:00' }]);
    expect(groups.map((g) => [g.day, g.items.length])).toEqual([['2026-12-13', 2], ['2026-12-12', 1]]);
    expect(dayLabel('2026-12-13')).toMatch(/2026/);
    expect(costText({ costAmount: null, costCurrency: null })).toBe('Cost not reported yet');
    expect(costText({ costAmount: 1.5, costCurrency: 'INR' })).toBe('1.5 INR');
    expect(contactTitle({ name: '', role: '', phone: '', whatsapp: '', email: '' }, 0)).toBe('Primary contact');
    expect(contactTitle({ name: '', role: '', phone: '', whatsapp: '', email: '' }, 2)).toBe('Contact 3');
    expect(networkOf('Channel', 'https://youtu.be/x')).toBe('youtube');
    expect(networkOf('Shop', 'https://blue.in')).toBeNull();
    expect(mapQuery({ name: 'Blue', area: 'Baner', city: 'Pune', mapLink: '' })).toBe('Blue, Baner, Pune');
    expect(firstWith(view().contacts, 'phone')?.name).toBe('Asha');
    expect(leadTabs(view()).map((t) => t.value)).toEqual(['overview', 'quality', 'contacts', 'social', 'services', 'custom-fields', 'media', 'reminders', 'manual-logs', 'campaigns', 'bookings', 'meetings', 'nearby', 'communications', 'whatsapp', 'chats', 'survey', 'external-surveys', 'website']);
    // A business that does not use services has no empty tab for them.
    const noServices = { ...usualGroups, services: { every: false, leadTypes: [] } };
    expect(leadTabs(view({ groups: noServices }, { profile: '{}' })).map((t) => t.value)).not.toContain('services');
  });
});

describe('lead page', () => {
  it('shows the hero, stat tiles and the overview, and opens the quality tab from the ring', async () => {
    base();
    open();
    expect(await screen.findByRole('heading', { name: 'Blue Cafe', level: 1 })).toBeInTheDocument();
    expect(screen.getByText('#food #pune')).toBeInTheDocument();
    expect(screen.getAllByText('Followers').length).toBeGreaterThan(0);
    expect(screen.getAllByText('12,000')).toHaveLength(2);
    expect(screen.getByText('Assigned to Sam')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Profile' })).toBeInTheDocument();
    expect(screen.getByText('5k a reel')).toBeInTheDocument();
    expect(screen.getByTitle('Map of Blue Cafe, Baner, Pune')).toBeInTheDocument();
    expect(screen.getByText('Met at the fair')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'WhatsApp' })).toHaveAttribute('href', 'https://wa.me/919876543210');
    await userEvent.click(screen.getByTitle('Open the quality tab'));
    await waitFor(() => expect(screen.getByRole('tab', { name: 'Quality' })).toHaveAttribute('aria-selected', 'true'));
  });

  it('disables contact actions with a reason when details are missing', async () => {
    base({ [`GET ${CRM}/leads/l1/view`]: view({ contacts: [], counts: { contacts: 0, social: 0, services: 0, notes: 0, communications: 0 } }) });
    open('contacts');
    expect(await screen.findByText('No contacts on file yet.')).toBeInTheDocument();
    expect(screen.getByLabelText('Email: No email on file')).toBeInTheDocument();
    expect(screen.getByLabelText('WhatsApp: No WhatsApp number on file')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Call' })).toBeDisabled();
  });

  it('lists contacts, social links, services and dynamic values', async () => {
    base();
    open('contacts');
    expect(await screen.findByRole('heading', { name: 'Asha' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Contact 2' })).toBeInTheDocument();
    expect(screen.getByText('Primary')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'email contact' })).toHaveLength(2);
    await userEvent.click(screen.getByRole('tab', { name: /^Social(?! Chats)/ }));
    expect(await screen.findByText('View only. To change these, edit the lead and open its Social step.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'https://youtube.com/blue' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Services/ }));
    expect(await screen.findByRole('heading', { name: 'Pop-ups' })).toBeInTheDocument();
    expect(screen.getByText('No description.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Custom Fields/ }));
    expect(await screen.findByText('Seats')).toBeInTheDocument();
    expect(screen.getByText('40')).toBeInTheDocument();
  });

  it('shows the campaigns the lead was in and its reminders', async () => {
    base({
      [`GET ${CRM}/leads/l1/campaigns`]: {
        items: [{ id: 'b1', name: 'Diwali offer', channel: 'email', status: 'sent', deleted: false, counts: { opened: 1 }, events: [{ id: 'm1', event: 'opened', status: 'read', channel: 'email', recipient: 'asha@blue.in', subject: 'Offer', error: null, at: '2026-12-01T10:00:00Z' }] }],
        summary: { campaigns: 1, messages: 1, sent: 1, delivered: 1, opened: 1, failed: 0, queued: 0 },
      },
      [`GET ${CRM}/reminders`]: { items: [{ id: 'r1', kind: 'reminder', entityType: 'creator', lead: 'l1', leadName: 'Blue Cafe', title: 'Call back', dueAt: '2026-12-20T10:00:00Z', notes: '', status: 'pending', assignedTo: '', createdBy: 'sam@acme.com', createdAt: '2026-12-01T10:00:00Z', updatedAt: '2026-12-01T10:00:00Z', version: 1 }] },
    });
    open('campaigns');
    expect(await screen.findByRole('heading', { name: 'Diwali offer' })).toBeInTheDocument();
    expect(screen.getAllByText('Opened')).toHaveLength(2);
    await userEvent.click(screen.getByRole('tab', { name: 'Reminders' }));
    expect(await screen.findByText('Call back')).toBeInTheDocument();
  });

  it('shows the meetings booked with the lead', async () => {
    base({ [`GET ${CRM}/leads/l1/visits`]: { total: 1, upcoming: 0, items: [{ id: 'b1', number: 'B-1', what: 'Intro call', kind: 'service', startsAt: '2020-01-01T10:00:00Z', status: 'completed', guests: 1, result: 'approved', resultNote: '', decidedBy: '' }] } });
    open('bookings');
    expect(await screen.findByRole('heading', { name: 'Intro call' })).toBeInTheDocument();
  });

  it('shows the meetings of the note taker, and how many there are on the tab', async () => {
    base({ [`GET ${CRM}/leads/l1/view`]: view({ counts: { contacts: 2, social: 2, services: 2, notes: 1, communications: 2, meetings: 3 } }), [`GET ${CRM}/leads/l1/meetings`]: meetings([meeting()]) });
    open('meetings');
    expect(await screen.findByRole('heading', { name: 'Kickoff' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /Meetings/ })).toHaveTextContent('3');
  });

  it('says on the page and in the hero that the lead is already a member or customer', async () => {
    base({ [`GET ${CRM}/leads/l1/view`]: view({ known: known([person()]) }) });
    open();
    expect(await screen.findByText('Already a customer')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Member or customer' })).toBeInTheDocument();
    expect(screen.getByText('Asha Rao')).toBeInTheDocument();
  });

  it('shows the box without a chip when the lead matches nobody', async () => {
    base({ [`GET ${CRM}/leads/l1/view`]: view({ known: known() }) });
    open();
    expect(await screen.findByText(/^Not a known member or customer/)).toBeInTheDocument();
    expect(screen.queryByText(/^Already a/)).not.toBeInTheDocument();
  });

  it('reloads the lead when a person is said to be the same', async () => {
    const api = base({ [`GET ${CRM}/leads/l1/view`]: view({ known: known([person()]) }), [`PUT ${CRM}/leads/l1/people`]: known([], [person()]) });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Asha Rao is not the same person' }));
    await waitFor(() => expect(api.to(`GET ${CRM}/leads/l1/view`).length).toBeGreaterThan(1));
  });

  it('shows the leads near this one', async () => {
    base({ [`GET ${CRM}/leads/l1/nearby`]: { centre: null, radiusKm: 5, items: [], total: 0, truncated: false, unlocated: 0, why: 'No place yet.' } });
    open('nearby');
    expect(await screen.findByText('No place yet.')).toBeInTheDocument();
  });

  it('opens Ask AI beside the page and the new tabs', async () => {
    base({
      [`GET ${CRM}/leads/l1/ai`]: { lead: 'l1', messages: [] },
      [`GET ${CRM}/leads/l1/ai/context`]: { leadName: 'Blue Cafe', leadType: 'creator', tokens: 10, bytes: 100, sources: 1, stats: [] },
      [`GET ${CRM}/leads/l1/website-pages`]: { website: 'blue.in', pages: [], unfetched: 0, limit: { min: 1, max: 200, initial: 20 } },
      [`GET ${CRM}/leads/l1/social`]: { threads: [] },
    });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Ask AI' }));
    expect(await screen.findByText('About Blue Cafe')).toBeInTheDocument();
    expect(await screen.findByText('10 tokens · 0.1 KB from 1 sources')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New conversation' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Website' }));
    expect(await screen.findByText('No pages saved yet. Click “Scrape pages” to discover the site’s pages.')).toBeInTheDocument();
    expect(screen.getAllByTitle('Map of Blue Cafe, Baner, Pune').length).toBeGreaterThan(0);
    await userEvent.click(screen.getByRole('tab', { name: 'Social Chats' }));
    expect(await screen.findByText('No social chats match this person’s handle, phone or email.')).toBeInTheDocument();
  });

  it('shows a problem when the lead cannot be loaded', async () => {
    mockApi({ [`GET ${CRM}/leads/l1/view`]: { status: 404, body: { error: 'Lead not found.' } }, [`GET ${CRM}/calls/active`]: { call: null } });
    open();
    expect(await screen.findByText('Lead not found.')).toBeInTheDocument();
  });
});

describe('whatsapp tab', () => {
  it('opens the chat of the lead', async () => {
    base({ [`GET ${CRM}/leads/l1/whatsapp`]: { numbers: [], messages: [], doNotContact: false, templates: [] } });
    open('whatsapp');
    expect(await screen.findByText(/No messages yet/)).toBeInTheDocument();
  });
});

describe('communications tab', () => {
  it('filters by type, searches, and asks for a transcript and a summary', async () => {
    const withTranscript = callLog({ transcriptStatus: 'READY', transcriptSegments: [{ seq: 1, speaker: 'AGENT', text: 'Hello there' }, { seq: 2, speaker: 'LEAD', text: 'Hi' }] });
    const api = base({
      [`GET ${CRM}/comms`]: { items: [log(), callLog({ id: 'k2' }), withTranscript], total: 3, counts: { EMAIL: 1, CALL: 2 } },
      [`POST ${CRM}/comms/k2/transcript`]: callLog({ id: 'k2', transcriptStatus: 'FAILED' }),
      [`POST ${CRM}/comms/k1/summary`]: { ...withTranscript, summary: { status: 'READY', text: 'Keen on a pilot.', keyPoints: ['Wants pricing'], sentiment: 'POSITIVE', outcome: 'Pilot', followUps: ['Send deck'], reminderId: 'r1', error: '', generatedAt: null } },
    });
    open('communications');
    expect(await screen.findByText('All (3)')).toBeInTheDocument();
    expect(screen.getByText('Hello')).toBeInTheDocument();
    expect(screen.getByText('You:')).toBeInTheDocument();
    await userEvent.click(screen.getByText('Call (2)'));
    await waitFor(() => expect(api.to(`GET ${CRM}/comms`).at(-1)!.query.get('type')).toBe('CALL'));
    await userEvent.type(screen.getByLabelText('Search calls and emails'), 'pilot');
    await waitFor(() => expect(api.to(`GET ${CRM}/comms`).at(-1)!.query.get('search')).toBe('pilot'));
    await userEvent.click(screen.getAllByRole('button', { name: 'Get transcript' })[0]!);
    expect(await screen.findByRole('button', { name: 'Retry transcript' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Generate summary' }));
    expect(await screen.findByText('Keen on a pilot.')).toBeInTheDocument();
    expect(screen.getByText('Follow-up reminder created')).toBeInTheDocument();
    expect(screen.getByText('Send deck')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/comms/k1/summary`)[0]!.body).toEqual({ force: false });
  });

  it('saves a pasted transcript', async () => {
    const api = base({
      [`GET ${CRM}/comms`]: { items: [callLog()], total: 1, counts: { EMAIL: 0, CALL: 1 } },
      [`PUT ${CRM}/comms/k1/transcript`]: callLog({ transcriptStatus: 'READY', transcript: 'Agent: Hello' }),
    });
    open('communications');
    await userEvent.click(await screen.findByRole('button', { name: 'Paste transcript' }));
    const dialog = await screen.findByRole('dialog', { name: 'Paste transcript' });
    await userEvent.type(within(dialog).getByLabelText('Transcript'), 'Agent: Hello');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save transcript' }));
    expect(await screen.findByText('Agent: Hello')).toBeInTheDocument();
    expect(api.to(`PUT ${CRM}/comms/k1/transcript`)[0]!.body).toEqual({ transcript: 'Agent: Hello' });
  });

  it('says when there is nothing yet', async () => {
    base({ [`GET ${CRM}/comms`]: { items: [], total: 0, counts: { EMAIL: 0, CALL: 0 } } });
    open('communications');
    expect(await screen.findByText('No communication yet. Email or call from the actions above to start the log.')).toBeInTheDocument();
  });
});

describe('email compose', () => {
  const options = {
    templates: [{ id: 't1', name: 'Intro', subject: 'Hi {{ name }}', audience: 'any', placeholders: ['name', 'promo'], samples: { promo: 'X10' }, attachments: 1 }],
    variables: { name: 'Blue Cafe', email: 'asha@blue.in' },
    providers: [{ id: 'default', name: 'Default email connection', isDefault: true }],
    to: ['asha@blue.in', 'team@blue.in'],
    subject: 'Regarding Blue Cafe',
  };

  it('fills a template from the lead, previews it and sends it', async () => {
    const api = base({
      [`GET ${CRM}/leads/l1/compose`]: options,
      [`POST ${CRM}/leads/l1/compose/preview`]: { subject: 'Hi Blue Cafe', html: '<p>Hello Blue Cafe</p>', errors: [], attachments: [] },
      [`POST ${CRM}/leads/l1/email`]: { ok: true, message: 'Email to asha@blue.in queued.', log: log() },
      [`GET ${CRM}/comms`]: { items: [], total: 0, counts: { EMAIL: 0, CALL: 0 } },
    });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Email' }));
    expect(await screen.findByText('Email · Blue Cafe')).toBeInTheDocument();
    expect(screen.getByLabelText('Subject')).toHaveValue('Regarding Blue Cafe');
    await userEvent.click(screen.getByRole('button', { name: 'Send email' }));
    expect(await screen.findByText('Pick a saved template.')).toBeInTheDocument();
    await pick('Template', 'Intro');
    expect(screen.getByLabelText('promo')).toHaveValue('X10');
    expect(screen.getByLabelText('name')).toHaveValue('Blue Cafe');
    expect(screen.getByText('1 attachment will be sent.')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`POST ${CRM}/leads/l1/compose/preview`).length).toBeGreaterThan(0), { timeout: 3000 });
    expect(api.to(`POST ${CRM}/leads/l1/compose/preview`)[0]!.body).toEqual({ template: 't1', values: { name: 'Blue Cafe', promo: 'X10' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send email' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/leads/l1/email`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/leads/l1/email`)[0]!.body).toMatchObject({ to: 'asha@blue.in', mode: 'template', template: 't1', subject: 'Regarding Blue Cafe', provider: 'default' });
    expect(await screen.findByText('Email to asha@blue.in queued.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText('Email · Blue Cafe')).not.toBeInTheDocument());
  });

  it('sends simple text and shows a refusal in the window', async () => {
    const api = base({
      [`GET ${CRM}/leads/l1/compose`]: { ...options, templates: [] },
      [`POST ${CRM}/leads/l1/email`]: { status: 422, body: { error: 'Enter a valid email', fields: { to: 'Enter a valid email' } } },
    });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Email' }));
    expect(await screen.findByText('No active templates — create one under Email Templates.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Simple Text' }));
    await userEvent.type(screen.getByLabelText('Message'), 'Hello there');
    await userEvent.click(screen.getByRole('button', { name: 'Send email' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/leads/l1/email`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/leads/l1/email`)[0]!.body).toMatchObject({ mode: 'text', body: 'Hello there' });
    expect((await screen.findAllByText('Enter a valid email')).length).toBeGreaterThan(0);
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByText(/^Email · /)).not.toBeInTheDocument());
  });
});

describe('call window', () => {
  const setup = {
    configured: true, provider: 'DEFAULT', fromNumber: null, agentNumber: '+91 90000 00000', recordingEnabled: false, liveTranscription: false, note: 'Your phone rings first.',
    providers: [{ provider: 'DEFAULT', label: 'Default call connection', configured: true, fromNumber: null, recordingEnabled: false, liveTranscription: false, supportsHold: false, realtimeAi: false }],
  };

  it('places a call, shows it live, ends it and offers to call again', async () => {
    const live = callLog({ status: 'RINGING', live: true, createdAt: new Date().toISOString(), updatedAt: null });
    const api = base({
      [`GET ${CRM}/calls/setup`]: setup,
      [`POST ${CRM}/calls`]: { log: live, call: record({ status: 'queued' }, { id: 'call1' }) },
      [`GET ${CRM}/calls/k1`]: live,
      [`POST ${CRM}/calls/k1/control`]: callLog({ status: 'COMPLETED', live: false, ended: true }),
    });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Call' }));
    expect(await screen.findByText('Call · Blue Cafe')).toBeInTheDocument();
    expect(await screen.findByLabelText('Your phone')).toHaveValue('+91 90000 00000');
    expect(screen.getByLabelText('Call from')).toHaveValue('The number of the call connection');
    await userEvent.click(screen.getByRole('button', { name: 'Start Call' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/calls`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/calls`)[0]!.body).toMatchObject({ lead: 'l1', to: '+91 98765 43210', agentPhone: '+91 90000 00000', contactName: 'Asha' });
    expect(await screen.findByText('Ringing…')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'End call' }));
    expect(await screen.findByRole('button', { name: 'Call again' })).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/calls/k1/control`)[0]!.body).toEqual({ action: 'END' });
    await userEvent.click(screen.getByRole('button', { name: 'Call again' }));
    expect(await screen.findByRole('button', { name: 'Start Call' })).toBeInTheDocument();
  });

  it('brings back a live call after a reload and asks before closing it', async () => {
    const live = callLog({ status: 'IN_PROGRESS', live: true, createdAt: new Date().toISOString(), updatedAt: null });
    const api = base({
      [`GET ${CRM}/calls/active`]: { call: live },
      [`GET ${CRM}/calls/k1`]: live,
      [`POST ${CRM}/calls/k1/control`]: callLog({ status: 'COMPLETED', live: false }),
    });
    open();
    expect(await screen.findByText('In call')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    const dialog = await screen.findByRole('dialog', { name: 'The call is still active' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Continue call' }));
    expect(screen.getByText('In call')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'Close' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'The call is still active' })).getByRole('button', { name: 'End call and close' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/calls/k1/control`)).toHaveLength(1));
    await waitFor(() => expect(screen.queryByText(/^Call · /)).not.toBeInTheDocument());
  });
});

describe('manual logs', () => {
  const note = {
    id: 'n1', summary: 'Visit', bodyHtml: '<p>Met the owner</p>', bodyText: 'Met the owner', mentions: [], createdBy: 'sam@acme.com', createdAt: new Date().toISOString(),
    updatedBy: null, updatedAt: null, deleted: false, deletedBy: null, deletedAt: null, canChange: true, version: 1,
  };
  const gone = { ...note, id: 'n2', summary: '', bodyHtml: '', bodyText: '', deleted: true, canChange: false };
  const answer = { logs: [note, gone], history: [{ id: 'h1', type: 'NOTE_CREATED', target: 'n1', summary: 'Visit', createdBy: 'sam@acme.com', createdAt: note.createdAt }], activity: [] };

  it('lists logs by day with history, deleted placeholders and the author dialog', async () => {
    base({ [`GET ${CRM}/leads/l1/notes`]: answer, 'GET /api/o/acme/staff': { items: [{ email: 'sam@acme.com', name: 'Sam', role: 'member' }] } });
    open('manual-logs');
    expect(await screen.findByText('Met the owner')).toBeInTheDocument();
    expect(screen.getByText(/· 2 logs$/)).toBeInTheDocument();
    expect(screen.getByText('This log was deleted')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Log activity' }));
    expect(screen.getByText('Created')).toBeInTheDocument();
    await userEvent.click(screen.getAllByRole('button', { name: 'sam@acme.com' })[0]!);
    const dialog = await screen.findByRole('dialog', { name: 'Sam' });
    expect(within(dialog).getByText('Member')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await pick('Range', 'Last 7 days');
    expect(screen.getByText('Met the owner')).toBeInTheDocument();
  });

  it('shows an unknown user when the author left the team', async () => {
    base({ [`GET ${CRM}/leads/l1/notes`]: answer, 'GET /api/o/acme/staff': { items: [] } });
    open('manual-logs');
    await userEvent.click((await screen.findAllByRole('button', { name: 'sam@acme.com' }))[0]!);
    expect(await screen.findByText('This person is no longer on the CRM team, so their contact details are hidden.')).toBeInTheDocument();
  });

  it('refuses an empty log and deletes after confirming', async () => {
    const api = base({ [`GET ${CRM}/leads/l1/notes`]: answer, [`DELETE ${CRM}/leads/l1/notes/n1`]: { ...note, deleted: true } });
    open('manual-logs');
    await userEvent.click(await screen.findByRole('button', { name: 'New log' }));
    expect(await screen.findByRole('dialog', { name: 'New manual log' })).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Title (optional)'), 'Call');
    await userEvent.click(screen.getByRole('button', { name: 'Save log' }));
    expect(await screen.findByText('Write something in the log before saving.')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/leads/l1/notes`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }, { timeout: 10_000 }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete this log?' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${CRM}/leads/l1/notes/n1`)).toHaveLength(1));
  });

  it('edits a log', async () => {
    const api = base({ [`GET ${CRM}/leads/l1/notes`]: answer, [`PUT ${CRM}/leads/l1/notes/n1`]: { ...note, summary: 'Visit 2' } });
    open('manual-logs');
    await screen.findByText('Met the owner');
    await userEvent.click(screen.getAllByRole('button', { name: 'Edit' }).at(-1)!);
    const dialog = await screen.findByRole('dialog', { name: 'Edit manual log' });
    const title = within(dialog).getByLabelText('Title (optional)');
    await userEvent.clear(title);
    await userEvent.type(title, 'Visit 2');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/leads/l1/notes/n1`)).toHaveLength(1));
    expect(api.to(`PUT ${CRM}/leads/l1/notes/n1`)[0]!.body).toMatchObject({ summary: 'Visit 2', bodyHtml: '<p>Met the owner</p>' });
  });
});

describe('changing the stage from the lead page', () => {
  const withAllowed = (from: string) => {
    const at = stages.findIndex((s) => s.key === from);
    return stages.map((s, i) => ({ ...s, allowed: i >= at }));
  };

  it('turns the lead into a contact, a company and a deal', async () => {
    const api = base({
      [`GET ${CRM}/leads/l1/convert`]: { company: null, contact: 'Asha', email: '', phone: '', deal: 'Blue Cafe', value: null, found: { company: null, contact: null, deal: null }, converted: false },
      [`POST ${CRM}/leads/l1/convert`]: { company: null, contact: { id: 'p1', name: 'Asha' }, deal: null },
    });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Convert' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Convert' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Convert this lead' })).getByRole('button', { name: 'Convert' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/leads/l1/convert`)).toHaveLength(1));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Convert this lead' })).not.toBeInTheDocument());
  });

  it('moves the lead forward, and shows why a move failed', async () => {
    const api = base({ [`POST ${CRM}/leads/l1/status`]: { status: 409, body: { error: 'Someone else changed this lead.' } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Change stage' }));
    const dialog = await screen.findByRole('dialog', { name: 'Change stage' });
    expect(within(dialog).getByText('Blue Cafe is in “New”. A lead only moves forward, so this cannot be undone.')).toBeInTheDocument();
    expect(within(dialog).getByText('To move on: We know who decides.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Move' }));
    expect(await within(dialog).findByText('Pick the new stage')).toBeInTheDocument();
    await pick('New stage', 'Contacted', dialog);
    expect(within(dialog).queryByLabelText('Reason (optional)')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Move' }));
    expect(await within(dialog).findByText('Someone else changed this lead.')).toBeInTheDocument();
    api.set(`POST ${CRM}/leads/l1/status`, { lead: {}, status: {} });
    const reads = api.to(`GET ${CRM}/leads/l1/view`).length;
    await userEvent.click(within(dialog).getByRole('button', { name: 'Move' }));
    expect(await screen.findByText('Blue Cafe moved to Contacted')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/leads/l1/status`).at(-1)!.body).toEqual({ stage: 'contacted', version: 3 });
    await waitFor(() => expect(api.to(`GET ${CRM}/leads/l1/view`).length).toBeGreaterThan(reads));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('cannot pick an earlier stage, and a lost lead needs no reason', async () => {
    const api = base({ [`GET ${CRM}/leads/l1/view`]: view({ stages: withAllowed('qualified') }, { pipelineStage: 'qualified' }), [`POST ${CRM}/leads/l1/status`]: { lead: {}, status: {} } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Change stage' }));
    const dialog = await screen.findByRole('dialog', { name: 'Change stage' });
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'New stage' }));
    expect(await screen.findByRole('option', { name: 'New' })).toHaveAttribute('aria-disabled', 'true');
    await userEvent.click(screen.getByRole('option', { name: 'Lost' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Move' }));
    expect(await screen.findByText('Blue Cafe moved to Lost')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/leads/l1/status`)[0]!.body).toEqual({ stage: 'lost', version: 3 });
  });

  it('says when a lead has no stage, cancels, and stops at the last stage', async () => {
    const api = base({ [`GET ${CRM}/leads/l1/view`]: view({}, { pipelineStage: '' }) });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Change stage' }));
    const dialog = await screen.findByRole('dialog', { name: 'Change stage' });
    expect(within(dialog).getByText(/Blue Cafe is in “no stage”/)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    cleanup();
    api.set(`GET ${CRM}/leads/l1/view`, view({ stages: withAllowed('lost') }, { pipelineStage: 'lost' }));
    open();
    expect(await screen.findByLabelText('Change stage: This lead is in its last stage.')).toBeInTheDocument();
  });
});
