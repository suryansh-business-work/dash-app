import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { CampaignLogs, CampaignRecipients } from './Campaigns.tsx';
import { asked, asMember, asOwner, found, SEARCH } from './fixtures.ts';

const CAMPAIGNS = SEARCH('campaign-logs');
const PEOPLE = SEARCH('campaign-recipient-logs');
const spring = record(
  { name: 'Spring offer', origin: 'marketing', key: 'marketing.campaigns:c1', channel: 'email', status: 'active', recipients: 40, sent: 30, delivered: 25, failed: 2, opened: 12, clicked: 4 },
  { id: 'c1' },
);
const offer = record({ name: 'Weekend offer', origin: 'crm', key: 'crm.broadcasts:b1', channel: 'whatsapp', status: 'done', recipients: 5 }, { id: 'b1' });
const mia = record({ summary: 'Mia', campaign: 'marketing.campaigns:c1', channel: 'email', recipient: 'mia@shop.in', status: 'delivered' }, { id: 'p1' });

beforeEach(() => window.localStorage.clear());

describe('Campaign logs', () => {
  it('lists the campaigns and opens one with its counts and the people it went to', async () => {
    const api = mockApi({ [CAMPAIGNS]: found([spring, offer]), [PEOPLE]: found([mia]) });
    renderPage(<CampaignLogs title="Campaign logs" />, asMember);
    expect(await screen.findByText('Spring offer')).toBeInTheDocument();
    expect(screen.getByText('Weekend offer')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('row', { name: 'Open Spring offer' }));

    const counts = await screen.findByRole('group', { name: 'What became of the campaign' });
    expect(counts).toHaveTextContent('People40');
    expect(counts).toHaveTextContent('Opened12');
    expect(counts).toHaveTextContent('Clicked4');
    expect(counts).not.toHaveTextContent('Replied');
    expect(screen.getByText('Marketing · Active')).toBeInTheDocument();
    expect(await screen.findByText('mia@shop.in')).toBeInTheDocument();
    await waitFor(() => expect(asked(api.to(PEOPLE).at(-1)).filters).toContainEqual(expect.objectContaining({ field: 'campaign', op: 'eq', value: 'marketing.campaigns:c1' })));

    await userEvent.click(screen.getByRole('button', { name: 'Back to the campaigns' }));
    await userEvent.click(await screen.findByRole('row', { name: 'Open Weekend offer' }));
    const other = await screen.findByRole('group', { name: 'What became of the campaign' });
    expect(other).toHaveTextContent('People5');
    expect(other).not.toHaveTextContent('Opened');
  });

  it('says so when nothing was sent yet, and nobody deletes these logs', async () => {
    mockApi({ [CAMPAIGNS]: found([]) });
    renderPage(<CampaignLogs title="Campaign logs" />, asOwner);
    expect(await screen.findByText(/No campaigns logged yet/)).toBeInTheDocument();
    expect(within(document.body).queryByRole('checkbox')).not.toBeInTheDocument();
  });

  it('keeps one tab for each place a campaign came from', async () => {
    const api = mockApi({ [CAMPAIGNS]: found([spring]) });
    renderPage(<CampaignLogs title="Campaign logs" />, asMember);
    await screen.findByText('Spring offer');
    await userEvent.click(screen.getByRole('tab', { name: 'CRM' }));
    await waitFor(() => expect(asked(api.to(CAMPAIGNS).at(-1)).filters).toContainEqual(expect.objectContaining({ field: 'origin', value: 'crm' })));
  });
});

describe('Campaign recipient logs', () => {
  it('lists every person of every campaign, by how far the message got', async () => {
    const api = mockApi({ [PEOPLE]: found([mia]) });
    renderPage(<CampaignRecipients title="Campaign recipients" />, asMember);
    expect(await screen.findByText('mia@shop.in')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Failed' }));
    await waitFor(() => expect(asked(api.to(PEOPLE).at(-1)).filters).toContainEqual(expect.objectContaining({ field: 'status', value: 'failed' })));
  });
});
