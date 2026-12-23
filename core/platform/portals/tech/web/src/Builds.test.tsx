import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { BuildsOverview, BuildSettings } from './api.ts';
import { BuildForm } from './Builds.tsx';
import { options, pick, press, TECH } from './fixtures.ts';

const CHANNELS = `${TECH}/builds/channels`;
const BUILDS = `${TECH}/builds`;
const off: BuildSettings = { enabled: false, channelId: '', channelName: '', problemChannelId: '', problemChannelName: '', events: ['build-failed', 'deployed'] };
const workspace = {
  team: 'Acme',
  channels: [
    { id: 'C1', name: 'builds', private: false, member: true },
    { id: 'C2', name: 'alerts', private: true, member: true },
    { id: 'C3', name: 'quiet', private: false, member: false },
  ],
};
const seen = (posts: BuildsOverview['posts'] = []): BuildsOverview => ({ settings: off, events: [], posts });
const post = (id: string, status: string, error: string | null = null) => ({ id, event: 'build-failed', title: 'Build 2 (1.4.0) failed', channel: 'alerts', status, error, by: 'olga@acme.com', at: '2026-12-22 10:00' });

const open = (initial: BuildSettings = off, disabled = false) => {
  const saved = vi.fn();
  renderPage(<BuildForm initial={initial} disabled={disabled} onSaved={saved} />, options());
  return saved;
};

describe('Build and release messages', () => {
  it('picks the channel from the workspace and saves it', async () => {
    const api = mockApi({ [`GET ${CHANNELS}`]: workspace, [`GET ${BUILDS}`]: seen(), [`PUT ${TECH}/settings/builds`]: { settings: {} } });
    const saved = open();
    expect(await screen.findByText('Nothing was sent yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('switch', { name: /Tell a Slack channel/ }));
    await userEvent.click(screen.getByLabelText('Channel'));
    expect(await screen.findByRole('option', { name: '#alerts (private)' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: '#quiet (add the app to it first)' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: '#builds' }));
    await waitFor(() => expect(screen.queryByRole('listbox')).not.toBeInTheDocument());
    await pick(document.body, 'Channel for what went wrong', '#alerts (private)');
    await userEvent.click(screen.getByLabelText('What to tell'));
    await userEvent.click(await screen.findByRole('option', { name: 'A release is live in a store' }));
    await userEvent.keyboard('{Escape}');
    await press(document.body, 'Save');
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/settings/builds`)[0]?.body).toEqual({ enabled: true, channelId: 'C1', problemChannelId: 'C2', events: ['build-failed', 'deployed', 'store-live'] });
    expect(saved).toHaveBeenCalled();
    expect(api.to(`GET ${BUILDS}`).length).toBeGreaterThan(1);
  });

  it('asks for a channel and for something to tell before it is switched on', async () => {
    const api = mockApi({ [`GET ${CHANNELS}`]: workspace, [`GET ${BUILDS}`]: seen() });
    open({ ...off, enabled: true, events: [] });
    await press(document.body, 'Save');
    expect(await screen.findByText('Pick the channel first.')).toBeInTheDocument();
    expect(screen.getByText('Pick at least one thing to tell.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/settings/builds`)).toHaveLength(0);
  });

  it('shows the server\'s word when the channel is not in the workspace', async () => {
    mockApi({
      [`GET ${CHANNELS}`]: workspace, [`GET ${BUILDS}`]: seen(),
      [`PUT ${TECH}/settings/builds`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { channelId: 'Pick a channel from the list of your Slack workspace.' } } },
    });
    open({ ...off, enabled: true, channelId: 'C9', channelName: 'gone' });
    await press(document.body, 'Save');
    expect(await screen.findByText('Pick a channel from the list of your Slack workspace.')).toBeInTheDocument();
  });

  it('keeps the saved channel when the workspace cannot be read, and tries again', async () => {
    const api = mockApi({ [`GET ${CHANNELS}`]: { status: 502, body: { error: 'Slack is not connected.' } }, [`GET ${BUILDS}`]: seen() });
    open({ ...off, enabled: true, channelId: 'C1', channelName: 'builds', problemChannelId: 'C2', problemChannelName: '' });
    expect(await screen.findByText('Slack is not connected.')).toBeInTheDocument();
    expect(screen.getByLabelText('Channel').parentElement).toHaveTextContent('#builds');
    expect(screen.getByLabelText('Channel for what went wrong').parentElement).toHaveTextContent('#C2');
    api.set(`GET ${CHANNELS}`, workspace);
    await press(document.body, 'Try again');
    await waitFor(() => expect(screen.queryByText('Slack is not connected.')).not.toBeInTheDocument());
    // A channel that is in the list is not added a second time.
    await userEvent.click(screen.getByLabelText('Channel'));
    expect(await screen.findAllByRole('option', { name: /#builds/ })).toHaveLength(1);
  });

  it('sends a test message and lists how the messages went', async () => {
    const api = mockApi({
      [`GET ${CHANNELS}`]: workspace,
      [`GET ${BUILDS}`]: seen([post('p1', 'sent'), post('p2', 'failed', 'channel_not_found')]),
      [`POST ${BUILDS}/test`]: { sent: true },
    });
    open({ ...off, enabled: true, channelId: 'C2', channelName: 'alerts' });
    const table = await screen.findByRole('table', { name: 'Messages sent' });
    expect(within(table).getByText('channel_not_found')).toBeInTheDocument();
    expect(within(table).getByText('Sent')).toBeInTheDocument();
    await press(document.body, 'Send a test message');
    expect(await screen.findByText('A test message is on its way.')).toBeInTheDocument();
    expect(api.to(`POST ${BUILDS}/test`)).toHaveLength(1);
    expect(api.to(`GET ${BUILDS}`).length).toBeGreaterThan(1);
  });

  it('cannot send a test before a channel is saved, and says when sending failed', async () => {
    mockApi({ [`GET ${CHANNELS}`]: workspace, [`GET ${BUILDS}`]: seen(), [`POST ${BUILDS}/test`]: { status: 502, body: { error: 'Slack is busy.' } } });
    const { unmount } = renderPage(<BuildForm initial={off} disabled={false} onSaved={vi.fn()} />, options());
    expect(await screen.findByRole('button', { name: 'Send a test message' })).toBeDisabled();
    unmount();
    open({ ...off, channelId: 'C1', channelName: 'builds' });
    await press(document.body, 'Send a test message');
    expect(await screen.findByText('Slack is busy.')).toBeInTheDocument();
  });

  it('is only to be read by those who may not change it', async () => {
    const api = mockApi({});
    open({ ...off, enabled: true, channelId: 'C1', channelName: 'builds' }, true);
    expect(await screen.findByRole('button', { name: 'Save' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Send a test message' })).toBeDisabled();
    expect(screen.queryByText('Messages sent')).not.toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });
});
