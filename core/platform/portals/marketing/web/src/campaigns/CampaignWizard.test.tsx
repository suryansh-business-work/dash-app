import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { API, definition, member } from '../fixtures.ts';
import { CampaignWizard } from './CampaignWizard.tsx';

type Editor = { label: string; value: string; onChange: (v: string) => void; helperText?: string };
// The real editors load on first use and are tested in platform-ui.
vi.mock('@dashapp/platform-ui', async (original) => {
  const box = (kind: string) => ({ label, value, onChange, helperText }: Editor) => <label>{`${label} (${kind})`}<textarea value={value} onChange={(e) => onChange(e.target.value)} />{helperText}</label>;
  return { ...(await original<object>()), RichTextEditor: box('rich'), CodeEditor: box('code') };
});

const onCancel = vi.fn();
const onDone = vi.fn();
beforeEach(() => { vi.clearAllMocks(); });
vi.setConfig({ testTimeout: 20_000 });

const lists = { items: [record({ name: 'Buyers', memberCount: 12 }, { id: 'a1' }), record({ name: 'Staff' }, { id: 'a2' })], total: 2, page: 1, pageSize: 100 };
const saved = record({ name: 'Winter', channel: 'email', status: 'planned' }, { id: 'c1' });
const hand = { reached: 0, leftOut: 0, reasons: [], items: [], total: 0, page: 1, pageSize: 25, hand: { exclude: ['a2', 'gone'], include: ['p1'], leaveOut: [] } };
const show = (id = '') => renderPage(<CampaignWizard id={id} onCancel={onCancel} onDone={onDone} />, { definition, session: member });
const next = () => userEvent.click(screen.getByRole('button', { name: 'Next' }));
const pick = async (label: string, option: string | RegExp) => {
  await userEvent.click(screen.getByLabelText(label));
  await userEvent.click(screen.getByRole('option', { name: option }));
};

describe('CampaignWizard', () => {
  it('checks each step and makes an email campaign, trying again without a second one', async () => {
    const api = mockApi({ [`GET ${API}/m/audiences`]: lists, [`POST ${API}/m/campaigns`]: saved, [`PUT ${API}/m/campaigns/c1`]: { ...saved, version: 2 }, [`PUT ${API}/campaigns/c1/people`]: { status: 500, body: { error: 'Lists could not be saved' } } });
    show();
    await screen.findByLabelText('Name');
    await next();
    expect(screen.getByText('Give the campaign a name')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Name'), 'Winter');
    await userEvent.type(screen.getByLabelText('Goal (optional)'), 'Ten orders');
    await next();
    await next();
    expect(screen.getByText('Pick the audience it goes to')).toBeInTheDocument();
    await pick('Goes to', 'Buyers (12 people)');
    await pick('But not to anyone in (optional)', 'Staff');
    await next();
    await next();
    expect(screen.getByText('Write a subject')).toBeInTheDocument();
    expect(screen.getByText('Write the message')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Subject'), 'Hello');
    await userEvent.type(screen.getByRole('textbox', { name: 'Message' }), 'Dear ');
    await userEvent.click(screen.getByRole('button', { name: 'First name' }));
    expect(screen.getByRole('textbox', { name: 'Message' })).toHaveValue('Dear {{first_name}}');
    await next();
    expect(screen.getByText('When it is launched')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Send at (optional)'), { target: { value: '2099-01-02T10:30' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save campaign' }));
    expect(await screen.findByText('Lists could not be saved')).toBeInTheDocument();
    expect(api.to(`POST ${API}/m/campaigns`)[0]?.body).toEqual({
      values: {
        name: 'Winter', goal: 'Ten orders', channel: 'email', audience: 'a1', subject: 'Hello', preheader: null, bodyMode: 'text', body: 'Dear {{first_name}}', design: null, template: null, params: null, mediaUrl: null, buttonLinks: null,
        scheduledAt: new Date('2099-01-02T10:30').toISOString(), status: 'planned',
      },
    });
    api.set(`PUT ${API}/campaigns/c1/people`, hand);
    await userEvent.click(screen.getByRole('button', { name: 'Save campaign' }));
    await waitFor(() => expect(onDone).toHaveBeenCalledWith('c1'));
    expect(api.to(`POST ${API}/m/campaigns`)).toHaveLength(1);
    expect(api.to(`PUT ${API}/campaigns/c1/people`).at(-1)?.body).toEqual({ exclude: ['a2'], include: [], leaveOut: [], kind: '' });
  });

  it('changes a formatted email and its lists', async () => {
    const old = record({ name: 'Winter', channel: 'email', status: 'planned', audience: 'a1', subject: 'Hi', preheader: 'New', bodyMode: 'rich', body: '<p>Hi</p>', scheduledAt: '2099-01-02T05:00:00.000Z' }, { id: 'c1' });
    const api = mockApi({ [`GET ${API}/m/audiences`]: lists, [`GET ${API}/m/campaigns/c1`]: old, [`GET ${API}/campaigns/c1/people`]: hand, [`PUT ${API}/m/campaigns/c1`]: old });
    show('c1');
    expect(await screen.findByRole('heading', { name: 'Edit Winter' })).toBeInTheDocument();
    await next();
    expect(screen.getByRole('button', { name: 'A deleted list' })).toBeInTheDocument();
    await next();
    await userEvent.click(screen.getByRole('button', { name: 'City' }));
    expect(screen.getByLabelText(/Message \(rich\)/)).toHaveValue('<p>Hi{{city}}</p>');
    await userEvent.clear(screen.getByLabelText(/Message \(rich\)/));
    await userEvent.type(screen.getByLabelText(/Message \(rich\)/), '<p></p>');
    await next();
    expect(screen.getByText(/Write the message/)).toBeInTheDocument();
    await pick('Format', 'HTML');
    await userEvent.type(screen.getByLabelText(/Message \(code\)/), '<img>');
    await userEvent.clear(screen.getByLabelText('Preview text (optional)'));
    await next();
    expect(screen.getByText('Staff, A deleted list')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save campaign' }));
    await waitFor(() => expect(onDone).toHaveBeenCalledWith('c1'));
    expect(api.to(`PUT ${API}/m/campaigns/c1`)[0]?.body).toMatchObject({ version: 1, values: { bodyMode: 'html', preheader: null, scheduledAt: '2099-01-02T05:00:00.000Z' } });
    expect(api.to(`PUT ${API}/campaigns/c1/people`)).toHaveLength(0);
  });

  it('makes a WhatsApp campaign from an approved template', async () => {
    const buy = { index: 0, text: 'Buy', url: 'https://m.example/c/', personal: true, ours: true };
    const template = { id: 't1', name: 'winter_offer', language: 'en', category: 'marketing', status: 'approved', reason: null, header: null, body: 'Hi {{1}}', footer: null, variables: 1, links: [buy] };
    const api = mockApi({ [`GET ${API}/m/audiences`]: lists, [`POST ${API}/m/campaigns`]: saved, [`GET ${API}/whatsapp/templates`]: { items: [template], buttonBase: 'https://m.example/c/{{1}}' } });
    show();
    await userEvent.type(await screen.findByLabelText('Name'), 'Winter');
    await pick('Channel', 'WhatsApp');
    await next();
    await pick('Goes to', 'Staff (0 people)');
    await next();
    await next();
    expect(screen.getByText('Name the approved template')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Approved template'), 'winter_offer');
    await userEvent.type(screen.getByLabelText('Values for the template (optional)'), 'Dear ');
    await userEvent.click(screen.getByRole('button', { name: 'Full name' }));
    await userEvent.type(screen.getByLabelText('Picture, video or document (optional)'), 'https://acme.com/a.jpg');
    await userEvent.type(await screen.findByLabelText('Page the button “Buy” opens'), 'https://acme.com/buy');
    await next();
    expect(within(screen.getByRole('group', { name: 'Time and review' })).getByText('winter_offer')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save campaign' }));
    await waitFor(() => expect(onDone).toHaveBeenCalledWith('c1'));
    expect(api.to(`POST ${API}/m/campaigns`)[0]?.body).toMatchObject({ values: { channel: 'whatsapp', template: 'winter_offer', params: 'Dear {{name}}', mediaUrl: 'https://acme.com/a.jpg', buttonLinks: 'https://acme.com/buy', body: null, subject: null, bodyMode: null, scheduledAt: null } });
  });

  it('lets AI write the email, and says which kind it is', async () => {
    const api = mockApi({
      [`GET ${API}/m/audiences`]: lists, [`GET ${API}/mail-rules`]: { kinds: [{ key: 'news', label: 'Newsletter' }], legal: {} },
      [`POST ${API}/campaigns/draft`]: { status: 409, body: { error: 'AI is off' } }, [`POST ${API}/m/campaigns`]: saved, [`PUT ${API}/campaigns/c1/people`]: hand,
    });
    show();
    await userEvent.type(await screen.findByLabelText('Name'), 'Winter');
    await userEvent.type(screen.getByLabelText('Goal (optional)'), 'Ten orders');
    await next();
    await pick('Goes to', 'Buyers (12 people)');
    await pick('Kind of email', 'Newsletter');
    await next();
    await userEvent.click(screen.getByRole('button', { name: 'Write with AI' }));
    await userEvent.click(screen.getByRole('button', { name: 'Close AI' }));
    await userEvent.click(screen.getByRole('button', { name: 'Write with AI' }));
    const about = screen.getByLabelText('What the email should do');
    expect(about).toHaveValue('Ten orders');
    await userEvent.type(about, ' this week');
    await userEvent.click(screen.getByRole('button', { name: 'Write it' }));
    expect(await screen.findByText('AI is off')).toBeInTheDocument();
    api.set(`POST ${API}/campaigns/draft`, { subject: 'Warm up', preheader: 'Soup', body: 'Hello {{first_name}}' });
    await pick('Format', 'HTML');
    await userEvent.click(screen.getByRole('button', { name: 'Write it' }));
    expect(await screen.findByRole('textbox', { name: 'Message' })).toHaveValue('Hello {{first_name}}');
    expect(screen.getByLabelText('Subject')).toHaveValue('Warm up');
    expect(screen.queryByRole('button', { name: 'Write it' })).toBeNull();
    expect(api.to(`POST ${API}/campaigns/draft`)[0]?.body).toEqual({ campaign: 'Winter', about: 'Ten orders this week', now: '' });
    await next();
    await userEvent.click(screen.getByRole('button', { name: 'Save campaign' }));
    await waitFor(() => expect(onDone).toHaveBeenCalledWith('c1'));
    expect(api.to(`PUT ${API}/campaigns/c1/people`)[0]?.body).toEqual({ exclude: [], include: [], leaveOut: [], kind: 'news' });
  });

  it('says when there is no audience, and when it cannot load', async () => {
    const api = mockApi({ [`GET ${API}/m/audiences`]: { ...lists, items: [] } });
    const first = show();
    await userEvent.type(await screen.findByLabelText('Name'), 'Winter');
    await next();
    expect(screen.getByText(/There are no audiences yet/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(onCancel).toHaveBeenCalled();
    first.unmount();
    api.set(`GET ${API}/m/audiences`, { status: 500, body: { error: 'Audiences are not available' } });
    show();
    expect(await screen.findByText('Audiences are not available')).toBeInTheDocument();
    api.set(`GET ${API}/m/audiences`, lists);
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByLabelText('Name')).toBeInTheDocument();
  });
});
