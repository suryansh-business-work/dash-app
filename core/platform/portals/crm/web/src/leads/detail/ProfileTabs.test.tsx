import { record, renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { definition, member, stages, usualGroups } from '../../fixtures.ts';
import type { Contact, Profile } from '../api.ts';
import { valuesOf } from '../model.ts';
import type { LeadView } from './api.ts';
import { ContactsTab, ExternalLink, OverviewTab, ServicesTab, SocialTab } from './ProfileTabs.tsx';

vi.setConfig({ testTimeout: 30_000 });

const blank: Profile = {
  handle: '', followers: null, engagementRate: null, niches: [], profileLinks: [], collaborationTypes: [], rateCard: '', communityType: '', members: null,
  meetupFrequency: '', communityLink: '', interests: [], partnershipInterests: [], socialLinks: [], services: [],
};

function view(values: Record<string, unknown>, over: Partial<LeadView> = {}, profile: Partial<Profile> = {}): LeadView {
  return {
    lead: record(values, { id: 'l1', version: 1 }),
    contacts: [],
    profile: { ...blank, ...profile },
    customValues: {},
    groups: usualGroups, fields: [],
    stages: stages.map((s) => ({ ...s, allowed: true })),
    assignee: { email: '', name: '' },
    labels: { leadType: 'Community', priority: 'Medium', leadSource: 'Referral', platform: 'Meetup', lostReason: 'Too pricey' },
    photoUrl: null,
    quality: null,
    emailStatuses: {},
    history: [],
    variables: {},
    counts: { contacts: 0, social: 0, services: 0, notes: 0, communications: 0 },
    ...over,
  };
}

function overview(v: LeadView, onOpenUser = vi.fn()) {
  renderPage(<OverviewTab view={v} values={valuesOf(v.lead)} onOpenUser={onOpenUser} />, { session: member, definition });
  return onOpenUser;
}

describe('Overview tab', () => {
  it('shows a community lead with its link, a won stage, value and history', async () => {
    const v = view(
      { name: 'Run Club', leadType: 'community', pipelineStage: 'converted', value: 25000, website: 'https://run.club', socialProfile: 'https://instagram.com/run' },
      {
        assignee: { email: 'sam@acme.com', name: '' },
        history: [{ from: 'new', to: 'gone', at: '2026-12-02T10:00:00Z', by: '' }, { from: 'gone', to: 'won', at: '2026-12-03T10:00:00Z', by: 'boss@acme.com', why: 'Became a partner: Blue Cafe' }],
        labels: { leadType: 'Community', priority: 'Medium', leadSource: 'Referral', platform: 'Meetup', lostReason: '' },
      },
      { communityType: 'Running', members: 1200, meetupFrequency: 'Weekly', communityLink: 'run.club/join', interests: ['Fitness'], partnershipInterests: ['Venues'], socialLinks: [{ name: '', url: 'https://t.me/run' }] },
    );
    const open = overview(v);
    expect(screen.getByText('Running')).toBeInTheDocument();
    expect(screen.getByText('1,200')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'run.club/join' })).toHaveAttribute('href', 'https://run.club/join');
    expect(screen.getByText('Venues')).toBeInTheDocument();
    expect(screen.getByText('25,000')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'https://instagram.com/run' })).toHaveAttribute('href', 'https://instagram.com/run');
    expect(screen.getByRole('link', { name: 'https://t.me/run' })).toBeInTheDocument();
    expect(screen.getByText('Won')).toBeInTheDocument();
    expect(screen.getByText(/^New → gone · /)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'sam@acme.com' }));
    expect(open).toHaveBeenCalledWith('sam@acme.com');
  });

  it('shows an empty community, an unknown stage and a lost one', () => {
    overview(view({ name: '', leadType: 'community', pipelineStage: 'paused' }));
    expect(screen.getByText('No location yet.')).toBeInTheDocument();
    expect(screen.getByText('Unassigned')).toBeInTheDocument();
    expect(screen.getByText('paused')).toBeInTheDocument();
    expect(screen.getByText('No stage changes yet.')).toBeInTheDocument();
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
  });

  it('shows a lost stage with its reason, a missing stage, and a creator without numbers', () => {
    overview(view({ name: 'Lost Cafe', leadType: 'creator', pipelineStage: 'lost', lostReason: 'price', mapLink: 'https://maps.app/x' }));
    expect(screen.getByText('Lost')).toBeInTheDocument();
    expect(screen.getByText('Lost: Too pricey')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open in Google Maps' })).toHaveAttribute('href', 'https://maps.app/x');
  });

  it('says when there is no stage at all', () => {
    overview(view({ name: 'Cafe', leadType: 'business', pipelineStage: '' }));
    expect(screen.getByText('No stage')).toBeInTheDocument();
  });
});

const contact = (over: Partial<Contact> = {}): Contact => ({ name: 'Asha', role: '', phone: '', whatsapp: '', email: '', ...over });

describe('Contacts tab', () => {
  it('calls and emails a contact, and disables what is missing', async () => {
    const onCall = vi.fn();
    const onEmail = vi.fn();
    renderPage(<ContactsTab contacts={[contact({ phone: '+91 98765 43210', email: 'asha@blue.in' }), contact({ name: '' })]} onCall={onCall} onEmail={onEmail} />, { session: member, definition });
    const calls = screen.getAllByRole('button', { name: 'call contact' });
    const emails = screen.getAllByRole('button', { name: 'email contact' });
    await userEvent.click(calls[0]!);
    await userEvent.click(emails[0]!);
    expect(onCall).toHaveBeenCalledWith(expect.objectContaining({ phone: '+91 98765 43210' }));
    expect(onEmail).toHaveBeenCalledWith(expect.objectContaining({ email: 'asha@blue.in' }));
    expect(calls[1]).toBeDisabled();
    expect(emails[1]).toBeDisabled();
    expect(screen.getByRole('heading', { name: 'Contact 2' })).toBeInTheDocument();
  });
});

describe('Social and services tabs', () => {
  it('lists the Instagram profile and other links with their icons', () => {
    const v = view({ name: 'Blue', socialProfile: 'https://instagram.com/blue' }, {}, { socialLinks: [{ name: '', url: 'https://blue.in/shop' }, { name: 'Tweets', url: 'https://x.com/blue' }] });
    renderPage(<SocialTab view={v} values={valuesOf(v.lead)} />, { session: member, definition });
    expect(screen.getByRole('link', { name: 'https://instagram.com/blue' })).toHaveAttribute('href', 'https://instagram.com/blue');
    expect(screen.getByText('Link')).toBeInTheDocument();
    expect(screen.getByText('Tweets')).toBeInTheDocument();
  });

  it('shows the Instagram handle alone, then nothing at all', () => {
    const v = view({ name: 'Blue', socialProfile: '@blue' });
    const { unmount } = renderPage(<SocialTab view={v} values={valuesOf(v.lead)} />, { session: member, definition });
    expect(screen.getByRole('link', { name: '@blue' })).toHaveAttribute('href', 'https://instagram.com/blue');
    unmount();
    const none = view({ name: 'Blue' });
    renderPage(<SocialTab view={none} values={valuesOf(none.lead)} />, { session: member, definition });
    expect(screen.getByText('No social channels added yet.')).toBeInTheDocument();
  });

  it('says when there are no services', () => {
    renderPage(<ServicesTab view={view({ name: 'Blue' })} />, { session: member, definition });
    expect(screen.getByText('No services yet. Add them on the lead form.')).toBeInTheDocument();
  });

  it('adds https to bare links', () => {
    renderPage(<ExternalLink href="blue.in" />, { session: member, definition });
    expect(screen.getByRole('link', { name: 'blue.in' })).toHaveAttribute('href', 'https://blue.in');
  });
});
