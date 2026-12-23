import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, stages, usualGroups } from '../../fixtures.ts';
import type { Contact, Profile } from '../api.ts';
import type { LeadView as View } from './api.ts';
import { CallProvider } from './CallWindow.tsx';
import { LeadView } from './LeadView.tsx';

// The call window keeps the call being set up in sessionStorage; start each test without one.
afterEach(() => sessionStorage.clear());

vi.setConfig({ testTimeout: 30_000 });

const L = `${CRM}/leads/l1`;
const blank: Profile = {
  handle: '', followers: null, engagementRate: null, niches: [], profileLinks: [], collaborationTypes: [], rateCard: '', communityType: '', members: null,
  meetupFrequency: '', communityLink: '', interests: [], partnershipInterests: [], socialLinks: [], services: [],
};
const contact = (over: Partial<Contact> = {}): Contact => ({ name: 'Asha', role: '', phone: '', whatsapp: '', email: '', ...over });

function view(values: Record<string, unknown>, over: Partial<View> = {}, profile: Partial<Profile> = {}): View {
  return {
    lead: record({ name: 'Blue Cafe', ...values }, { id: 'l1', version: 1 }),
    contacts: [],
    profile: { ...blank, ...profile },
    customValues: {},
    groups: usualGroups, fields: [],
    stages: stages.map((s) => ({ ...s, allowed: true })),
    assignee: { email: '', name: '' },
    labels: { leadType: '', priority: 'Medium', leadSource: '', platform: '', lostReason: '' },
    photoUrl: null,
    quality: null,
    emailStatuses: {},
    history: [],
    variables: {},
    counts: { contacts: 0, social: 0, services: 0, notes: 0, communications: 0 },
    ...over,
  };
}

function open(v: View, extra: Record<string, unknown> = {}, tab = '') {
  const api = mockApi({
    [`GET ${L}/view`]: v,
    [`GET ${CRM}/calls/active`]: { call: null },
    [`POST ${CRM}/email-statuses`]: { statuses: {} },
    ...extra,
  });
  const onEdit = vi.fn();
  renderPage(<CallProvider><LeadView id="l1" sectionPath="/o/acme/leads" onEdit={onEdit} /></CallProvider>, { session: member, definition, path: `/o/acme/leads/l1${tab ? `?selectedtab=${tab}` : ''}` });
  return { api, onEdit };
}

const tile = (label: string) => screen.getAllByText(label).map((el) => el.parentElement!.parentElement!.textContent).join(' | ');

describe('lead hero', () => {
  it('shows a business lead with an unknown stage, no score and WhatsApp from the phone, and calls from the menu', async () => {
    const { onEdit } = open(
      view({ pipelineStage: 'paused', priority: 'medium' }, {
        contacts: [contact({ phone: '+91 98765 43210' })],
        assignee: { email: 'kai@acme.com', name: '' },
        counts: { contacts: 1, social: 0, services: 1, notes: 0, communications: 0 },
      }, { services: [{ service: 'Catering', customName: '', description: '' }] }),
      {
        [`GET ${CRM}/calls/setup`]: { configured: true, provider: 'DEFAULT', fromNumber: null, agentNumber: null, recordingEnabled: false, liveTranscription: false, note: '', providers: [] },
        [`POST ${CRM}/calls/device`]: { id: 'k1', status: 'COMPLETED' },
        [`POST ${CRM}/call-prompts/table`]: { rows: [], total: 0 },
        [`GET ${CRM}/call-workflows`]: { workflows: [] },
        [`POST ${CRM}/ai-calls`]: { id: 'k2', status: 'RINGING', errorMessage: '' },
      },
    );
    expect(await screen.findByRole('heading', { name: 'Blue Cafe', level: 1 })).toBeInTheDocument();
    expect(screen.getAllByText('paused').length).toBeGreaterThan(0);
    expect(screen.getByText('Not scored')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'WhatsApp' })).toHaveAttribute('href', 'https://wa.me/919876543210');
    expect(tile('Contacts')).toContain('+91 98765 43210');
    expect(tile('Services')).toContain('Catering');
    expect(screen.getByText('Assigned to kai@acme.com')).toBeInTheDocument();
    expect(screen.getByLabelText('Email: No email on file')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    expect(onEdit).toHaveBeenCalled();

    await userEvent.click(screen.getByRole('button', { name: 'More call options' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Call on my phone' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Log call' }));
    expect(await screen.findByText('Call saved on the timeline')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'More call options' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'AI Call' }));
    await userEvent.type(await screen.findByLabelText(/Goal of the call/), 'Book a visit');
    await userEvent.click(screen.getByRole('button', { name: 'Start AI call' }));
    expect(await screen.findByText('AI call started')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'More call options' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'AI Call' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByText('AI Call · Blue Cafe')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'More call options' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Call on my phone' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByText('Call on my phone · Blue Cafe')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'More call options' }));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menuitem', { name: 'AI Call' })).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'More call options' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Call' }));
    expect(await screen.findByText('Call · Blue Cafe')).toBeInTheDocument();
  });

  it('shows a community lead that asked not to be contacted', async () => {
    open(view({ leadType: 'community', doNotContact: true, priority: 'low', company: 'Run Club Ltd' }, {
      contacts: [contact({ phone: '+91 98765 43210', email: 'asha@blue.in' })],
      quality: { score: 40, maxScore: 100, classification: 'cold', classificationLabel: 'Cold', qualification: 'unqualified', verification: 'verified', failedGates: [], factors: [] },
    }));
    expect(await screen.findByText('Do not contact')).toBeInTheDocument();
    expect(screen.getAllByText('Run Club Ltd').length).toBeGreaterThan(0);
    expect(screen.getByText('Cold')).toBeInTheDocument();
    expect(screen.getByLabelText('Email: This lead asked not to be contacted.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Call' })).toBeDisabled();
    expect(tile('Members')).toContain('—');
    expect(tile('Meetup frequency')).toContain('No interests added');
  });

  it('shows a community lead with members and interests', async () => {
    open(view({ leadType: 'community' }, {}, { members: 1200, communityType: 'Running', meetupFrequency: 'Weekly', interests: ['Fitness', 'Food', 'Travel'] }));
    expect((await screen.findAllByText('1,200')).length).toBeGreaterThan(0);
    expect(tile('Members')).toContain('Running');
    expect(tile('Meetup frequency')).toContain('Fitness, Food');
  });

  it('shows a creator without numbers and a business with nothing yet', async () => {
    open(view({ leadType: 'creator' }));
    expect(await screen.findByText('Platform not set')).toBeInTheDocument();
    expect(screen.getByText('None selected')).toBeInTheDocument();
  });

  it('shows a business lead with only an email and no services', async () => {
    open(view({ leadType: 'business', nextFollowUp: '' }, { contacts: [contact({ email: 'asha@blue.in' })], assignee: { email: 'kai@acme.com', name: 'Kai' } }));
    expect(await screen.findByText('Assigned to Kai')).toBeInTheDocument();
    expect(tile('Contacts')).toContain('asha@blue.in');
    expect(tile('Services')).toContain('None added');
    expect(tile('Next follow-up')).toContain('—');
  });
});

describe('lead tabs', () => {
  it('opens Logos & Images, Survey and Form Responses', async () => {
    open(view({}), {
      [`GET ${L}/media`]: { groups: [] },
      [`GET ${L}/surveys`]: { surveys: [], suggested: null, leadType: 'business', category: '', entries: [] },
      [`GET ${L}/form-responses`]: { emails: [], responses: [] },
    }, 'media');
    await screen.findByRole('heading', { name: 'Blue Cafe', level: 1 });
    await userEvent.click(screen.getByRole('tab', { name: /Survey/ }));
    expect(await screen.findByText('No surveys fit this lead yet. Add one in Settings › Lead surveys.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Form Responses/ }));
    expect(await screen.findByText('Add an email to a contact to match form responses.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Logos/ }));
    await waitFor(() => expect(screen.getByRole('tab', { name: /Logos/ })).toHaveAttribute('aria-selected', 'true'));
  });

  it('checks an email address from its badge', async () => {
    let checked = false;
    const { api } = open(view({}, { contacts: [contact({ email: 'asha@blue.in' })] }), {
      [`POST ${CRM}/email-statuses`]: () => ({ statuses: checked ? {} : { 'asha@blue.in': { status: 'not-checked' } } }),
      [`POST ${CRM}/tools/verify`]: () => { checked = true; return { results: [] }; },
    }, 'contacts');
    await userEvent.click(await screen.findByRole('button', { name: 'Check asha@blue.in' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/tools/verify`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/tools/verify`)[0]!.body).toEqual({ emails: ['asha@blue.in'], origin: 'single' });
    await waitFor(() => expect(api.to(`POST ${CRM}/email-statuses`).at(-1)!.body).toEqual({ emails: ['asha@blue.in'] }));
  });
});

describe('Ask AI beside the lead', () => {
  const email = (id: string, to?: string) => ({ id, type: 'EMAIL_DRAFT', status: 'PROPOSED', payload: { to, subject: `Draft ${id}`, body: 'Hello' }, resultMessage: null });
  const ai = (actions: unknown[]) => ({
    [`GET ${L}/ai`]: { lead: 'l1', messages: [{ id: 'a1', role: 'ASSISTANT', content: 'Try this.', actions, createdAt: '2026-12-12T10:00:00Z' }] },
    [`GET ${L}/ai/context`]: { leadName: 'Blue Cafe', leadType: 'business', tokens: 1, bytes: 10, sources: 1, stats: [] },
    [`POST ${L}/ai/a1/actions/x1`]: email('x1', 'boss@blue.in'),
    [`POST ${L}/ai/a1/actions/x2`]: email('x2'),
    [`GET ${L}/compose`]: { templates: [], variables: {}, providers: [], to: [], subject: '' },
  });

  it('opens drafts in the compose window, to the draft’s address or the lead’s, and starts a new conversation', async () => {
    const { api } = open(view({}, { contacts: [contact({ email: 'asha@blue.in' })] }), { ...ai([email('x1', 'boss@blue.in'), email('x2')]), [`DELETE ${L}/ai`]: { ok: true } });
    await userEvent.click(await screen.findByRole('button', { name: 'Ask AI' }));
    await screen.findByText('Try this.');
    await userEvent.click(screen.getAllByRole('button', { name: 'Review and send' })[0]!);
    expect(await screen.findByLabelText('To (email)')).toHaveValue('boss@blue.in');
    expect(screen.getByLabelText('Subject')).toHaveValue('Draft x1');
    expect(screen.getByLabelText('Message')).toHaveValue('Hello');
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getAllByRole('button', { name: 'Review and send' })[1]!);
    expect(await screen.findByLabelText('To (email)')).toHaveValue('asha@blue.in');
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));

    await userEvent.click(screen.getByRole('button', { name: 'New conversation' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Start a new conversation?' })).getByRole('button', { name: 'Start new' }));
    await waitFor(() => expect(api.to(`DELETE ${L}/ai`)).toHaveLength(1));
    await waitFor(() => expect(api.to(`GET ${L}/ai`)).toHaveLength(2));

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByText('Try this.')).not.toBeInTheDocument());
  });

  it('opens a draft without an address for a lead without email, and reloads reminders after a change', async () => {
    const reminder = { id: 'x3', type: 'CREATE_REMINDER', status: 'PROPOSED', payload: { title: 'Call', dueAt: '2026-12-20T04:30:00Z' }, resultMessage: null };
    const { api } = open(view({}), {
      ...ai([email('x2'), reminder]),
      [`POST ${CRM}/reminders`]: {},
      [`POST ${L}/ai/a1/actions/x3`]: { ...reminder, status: 'DONE' },
      [`GET ${CRM}/reminders`]: { items: [] },
    }, 'reminders');
    expect(await screen.findByText('No reminders for this lead yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask AI' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Review and send' }));
    expect(await screen.findByLabelText('To (email)')).toHaveValue('');
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getByRole('button', { name: 'Create reminder' }));
    await waitFor(() => expect(api.to(`GET ${CRM}/reminders`)).toHaveLength(2));
  });
});
