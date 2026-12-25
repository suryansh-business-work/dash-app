import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Settings as All } from './api.ts';
import { definition, member, noteTakerRules, options, TECH } from './fixtures.ts';
import { parseExpiry, Settings, TableApi } from './Settings.tsx';

const settings: All = {
  'rate-limits': { enabled: true, monitorOnly: false, exemptRoles: [], allowIps: '', blockIps: '', defaultMessage: 'Too many requests. Please slow down and try again shortly.', headers: true, logBlocks: true, logDays: 30, alertAfter: 10, portals: false },
  authentication: { jwtExpiresIn: '12h', jwtNoExpiry: false },
  deletions: { retentionDays: 30, places: ['Shop'], autoComplete: false, pageTitle: 'Delete your account', pageIntro: '' },
  it: { warnDays: 30, tell: ['desk@acme.com'] },
  releases: { recipients: ['ana@example.com'], auto: false },
  builds: { enabled: false, channelId: '', channelName: '', problemChannelId: '', problemChannelName: '', events: ['build-failed'] },
  'sign-ins': { keepDays: 180, logDays: 365, exceptionHours: 24 },
  'status-page': { title: 'Service status', intro: '', acceptReports: true, acceptSubscribers: true },
  backups: { enabled: false, frequency: 'daily', timeOfDay: '03:00', weekday: 0, keepLast: 7, utcOffset: '+00:00' },
  installers: { auto: false, keep: 5 },
  'note-taker': noteTakerRules,
};

describe('Settings', () => {
  it('reads token lifetimes', () => {
    expect(parseExpiry('12h')).toEqual({ value: 12, unit: 'h' });
    expect(parseExpiry('30M')).toEqual({ value: 30, unit: 'm' });
    expect(parseExpiry(null)).toEqual({ value: 7, unit: 'd' });
    expect(parseExpiry('soon')).toEqual({ value: 7, unit: 'd' });
  });

  it('checks the retention days before saving', async () => {
    const api = mockApi({ [`GET ${TECH}/settings`]: { settings, canManage: true }, [`PUT ${TECH}/settings/deletions`]: { settings } });
    renderPage(<Settings title="Settings" />, options());
    await userEvent.click(await screen.findByRole('tab', { name: 'Account deletions' }));
    const days = screen.getByLabelText('Days before an account is deleted');
    await userEvent.clear(days);
    await userEvent.type(days, '400');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use a whole number of days from 1 to 365.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/settings/deletions`)).toHaveLength(0);
    await userEvent.clear(days);
    await userEvent.type(days, '14');
    await userEvent.clear(screen.getByLabelText('Where customers are kept'));
    await userEvent.click(screen.getByRole('switch', { name: /Close a request by itself/ }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText(/Name the places customers are kept in first/)).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Where customers are kept'), { target: { value: 'Shop\n\n Newsletter ' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/settings/deletions`)[0]?.body).toEqual({ retentionDays: 14, places: ['Shop', 'Newsletter'], autoComplete: true, pageTitle: 'Delete your account', pageIntro: '' });
  });

  it('asks for people before the notes go out by themselves', async () => {
    const api = mockApi({ [`GET ${TECH}/settings`]: { settings, canManage: true }, [`PUT ${TECH}/settings/releases`]: { settings } });
    renderPage(<Settings title="Settings" />, options());
    await userEvent.click(await screen.findByRole('tab', { name: 'Release notes' }));
    const people = screen.getByLabelText('Who gets the notes');
    await userEvent.clear(people);
    await userEvent.click(screen.getByRole('switch', { name: /Send the notes by themselves/ }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Choose who gets the notes first.')).toBeInTheDocument();
    fireEvent.change(people, { target: { value: 'ana@example.com\nnobody' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('"nobody" is not an email address.')).toBeInTheDocument();
    fireEvent.change(people, { target: { value: 'ana@example.com\nbo@example.com' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/settings/releases`)[0]?.body).toEqual({ recipients: 'ana@example.com\nbo@example.com', auto: true });
  });

  it('checks and saves how long sign-ins are kept', async () => {
    const api = mockApi({ [`GET ${TECH}/settings`]: { settings, canManage: true }, [`PUT ${TECH}/settings/sign-ins`]: { settings } });
    renderPage(<Settings title="Settings" />, options());
    await userEvent.click(await screen.findByRole('tab', { name: 'Sign-ins' }));
    fireEvent.change(screen.getByLabelText('Days a sign-in is kept'), { target: { value: '3' } });
    fireEvent.change(screen.getByLabelText('Hours an exception counts'), { target: { value: '8' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use a whole number of days from 7 to 730.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Days a sign-in is kept'), { target: { value: '90' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/settings/sign-ins`)[0]?.body).toEqual({ keepDays: 90, logDays: 365, exceptionHours: 8 });
  });

  it('saves token lifetimes and rate-limit addresses', async () => {
    const api = mockApi({
      [`GET ${TECH}/settings`]: { settings, canManage: true },
      [`PUT ${TECH}/settings/authentication`]: { settings },
      [`PUT ${TECH}/settings/rate-limits`]: { settings },
    });
    renderPage(<Settings title="Settings" />, options());
    await userEvent.type(await screen.findByLabelText('Always allowed'), 'example.com');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('"example.com" is not an IP address or range.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Always allowed'));
    await userEvent.type(screen.getByLabelText('Always allowed'), '10.0.0.0/8');
    const portals = screen.getByRole('switch', { name: /own portals too/ });
    await userEvent.click(portals);
    expect(screen.getByText(/Try a new rule as "Monitor only" first/)).toBeInTheDocument();
    await userEvent.click(portals);
    for (const name of [/RateLimit headers/, 'Write down who is blocked']) await userEvent.click(screen.getByRole('switch', { name }));
    fireEvent.change(screen.getByLabelText('Days a finished block is kept'), { target: { value: '400' } });
    fireEvent.change(screen.getByLabelText('Refusals in an hour before the team hears'), { target: { value: '25' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use a whole number of days from 1 to 365.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Days a finished block is kept'), { target: { value: '60' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/settings/rate-limits`)[0]?.body).toMatchObject({ allowIps: '10.0.0.0/8', enabled: true, headers: false, logBlocks: false, logDays: 60, alertAfter: 25 });

    await userEvent.click(screen.getByRole('tab', { name: 'Authentication' }));
    expect(screen.getByLabelText('Duration')).toHaveValue(12);
    await userEvent.click(screen.getByRole('switch', { name: /Tokens never expire/ }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${TECH}/settings/authentication`)).toHaveLength(1));
    expect(api.to(`PUT ${TECH}/settings/authentication`)[0]?.body).toEqual({ jwtNoExpiry: true, jwtExpiresIn: null });
  });

  it('saves what the status page says', async () => {
    const api = mockApi({ [`GET ${TECH}/settings`]: { settings, canManage: true }, [`PUT ${TECH}/settings/status-page`]: { settings } });
    renderPage(<Settings title="Settings" />, options());
    await userEvent.click(await screen.findByRole('tab', { name: 'Status page' }));
    await userEvent.clear(screen.getByLabelText('Title'));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use from 1 to 80 characters.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Title'), 'Acme status');
    await userEvent.click(screen.getByRole('switch', { name: 'Visitors can report a problem' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/settings/status-page`)[0]?.body).toEqual({ title: 'Acme status', intro: '', acceptReports: false, acceptSubscribers: true });
  });

  it("leaves the platform team's sections out for an organization", async () => {
    mockApi({ [`GET ${TECH}/settings`]: { settings: { deletions: settings.deletions }, canManage: true } });
    renderPage(<Settings title="Settings" />, options());
    expect(await screen.findByLabelText('Days before an account is deleted')).toHaveValue(30);
    expect(screen.getAllByRole('tab').map((t) => t.textContent)).toEqual(['Account deletions', 'Table API']);
  });

  it('says when people hear that something ends, and who', async () => {
    const api = mockApi({ [`GET ${TECH}/settings`]: { settings, canManage: true }, [`PUT ${TECH}/settings/it`]: { settings } });
    renderPage(<Settings title="Settings" />, options());
    fireEvent.click(await screen.findByRole('tab', { name: 'IT' }));
    expect(screen.getByLabelText('Who gets the emails')).toHaveValue('desk@acme.com');
    fireEvent.change(screen.getByLabelText('Days before something ends'), { target: { value: '14' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${TECH}/settings/it`)[0]?.body).toEqual({ warnDays: 14, tell: 'desk@acme.com' }));
  });

  it('keeps the settings read-only for members', async () => {
    mockApi({ [`GET ${TECH}/settings`]: { settings, canManage: false } });
    renderPage(<Settings title="Settings" />, options(member));
    expect(await screen.findByText('Only the organization\'s owners and admins change these settings.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
  });

  it('shows a new table token once, and rotates and revokes it', async () => {
    const api = mockApi({
      [`GET ${TECH}/settings`]: { settings, canManage: false },
      [`GET ${TECH}/table-token`]: { hasToken: false, createdAt: null, lastUsedAt: null },
      [`POST ${TECH}/table-token`]: { hasToken: true, createdAt: '2026-12-12T10:00:00Z', lastUsedAt: null, token: 'tt_abc123' },
      [`DELETE ${TECH}/table-token`]: { hasToken: false, createdAt: null, lastUsedAt: null },
    });
    renderPage(<Settings title="Settings" />, options(member));
    await userEvent.click(await screen.findByRole('tab', { name: 'Table API' }));
    expect(await screen.findByTestId('table-api-token')).toHaveTextContent('No token yet.');
    api.set(`GET ${TECH}/table-token`, { hasToken: true, createdAt: '2026-12-12T10:00:00Z', lastUsedAt: null });
    await userEvent.click(screen.getByRole('button', { name: 'Generate token' }));
    expect(await screen.findByText('Copy your token now: it is shown only this once.')).toBeInTheDocument();
    expect(screen.getByTestId('table-api-token')).toHaveTextContent('tt_abc123');
    expect(screen.getByText(/\/api\/tech\/table\/acme\/issues\?token=tt_abc123/)).toBeInTheDocument();
    const card = screen.getByTestId('table-api-token').parentElement!;
    await screen.findByText(/Issued/);
    await userEvent.click(within(card).getByRole('button', { name: 'Revoke' }));
    expect(api.to(`DELETE ${TECH}/table-token`)).toHaveLength(1);
  });
});

describe('Settings: every tab', () => {
  it('shows a failed load', async () => {
    mockApi({ [`GET ${TECH}/settings`]: { status: 500, body: { error: 'Settings are unavailable.' } } });
    renderPage(<Settings title="Settings" />, options());
    expect(await screen.findByText('Settings are unavailable.')).toBeInTheDocument();
  });

  it('switches rate limiting to monitor only and shows a refused save', async () => {
    const api = mockApi({
      [`GET ${TECH}/settings`]: { settings, canManage: true },
      [`PUT ${TECH}/settings/rate-limits`]: { status: 409, body: { error: 'Someone else saved first.' } },
    });
    renderPage(<Settings title="Settings" />, options());
    await userEvent.click(await screen.findByRole('switch', { name: 'Rate limiting on' }));
    await userEvent.click(screen.getByRole('switch', { name: 'Monitor only: count, but block nobody' }));
    fireEvent.change(screen.getByLabelText('Exempt roles'), { target: { value: 'owner, admin,' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Someone else saved first.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/settings/rate-limits`)[0]?.body).toMatchObject({ enabled: false, monitorOnly: true, exemptRoles: ['owner', 'admin'] });
  });

  it('saves a token lifetime in days', async () => {
    const api = mockApi({ [`GET ${TECH}/settings`]: { settings, canManage: true }, [`PUT ${TECH}/settings/authentication`]: { settings } });
    renderPage(<Settings title="Settings" />, options());
    await userEvent.click(await screen.findByRole('tab', { name: 'Authentication' }));
    fireEvent.change(screen.getByLabelText('Duration'), { target: { value: '0' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use 1 or more.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Duration'), { target: { value: '3' } });
    await userEvent.click(screen.getByLabelText('Unit'));
    await userEvent.click(await screen.findByRole('option', { name: 'Days' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Settings saved.');
    expect(api.to(`PUT ${TECH}/settings/authentication`)[0]?.body).toEqual({ jwtNoExpiry: false, jwtExpiresIn: '3d' });
  });

  it('checks and saves a weekly backup schedule', async () => {
    const api = mockApi({ [`GET ${TECH}/settings`]: { settings, canManage: true }, [`PUT ${TECH}/settings/backups`]: { settings } });
    renderPage(<Settings title="Settings" />, options());
    await userEvent.click(await screen.findByRole('tab', { name: 'Backups' }));
    expect(screen.queryByLabelText('Day')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('switch', { name: 'Scheduled backups on' }));
    await userEvent.click(screen.getByLabelText('How often'));
    await userEvent.click(await screen.findByRole('option', { name: 'Weekly' }));
    await userEvent.click(screen.getByLabelText('Day'));
    await userEvent.click(await screen.findByRole('option', { name: 'Friday' }));
    fireEvent.change(screen.getByLabelText('Keep'), { target: { value: '120' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Keep from 1 to 90 scheduled backups.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Keep'), { target: { value: '14' } });
    fireEvent.change(screen.getByLabelText('Time'), { target: { value: '02:30' } });
    fireEvent.change(screen.getByLabelText('UTC offset'), { target: { value: '+05:30' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Settings saved.');
    expect(api.to(`PUT ${TECH}/settings/backups`)[0]?.body).toEqual({ enabled: true, frequency: 'weekly', weekday: 5, timeOfDay: '02:30', utcOffset: '+05:30', keepLast: 14 });
  });
});

describe('Table API', () => {
  it('shows a failed load', async () => {
    mockApi({ [`GET ${TECH}/table-token`]: { status: 500, body: { error: 'Tokens are unavailable.' } } });
    renderPage(<TableApi />, options());
    expect(await screen.findByText('Tokens are unavailable.')).toBeInTheDocument();
  });

  it('says when a token was last used, copies a new one and shows a failed rotation', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    const api = mockApi({
      [`GET ${TECH}/table-token`]: { hasToken: true, createdAt: '2026-12-01T10:00:00Z', lastUsedAt: '2026-12-11T10:00:00Z' },
      [`POST ${TECH}/table-token`]: { hasToken: true, createdAt: '2026-12-12T10:00:00Z', lastUsedAt: null, token: 'tt_new' },
    });
    renderPage(<TableApi />, options());
    const user = userEvent.setup();
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    expect(await screen.findByText(/last used/)).toBeInTheDocument();
    expect(screen.getByTestId('table-api-token')).toHaveTextContent('A token is active.');
    await user.click(screen.getByRole('button', { name: 'Rotate token' }));
    await user.click(await screen.findByRole('button', { name: 'Copy' }));
    expect(writeText).toHaveBeenCalledWith('tt_new');

    api.set(`POST ${TECH}/table-token`, { status: 500, body: { error: 'Could not rotate the token.' } });
    await user.click(screen.getByRole('button', { name: 'Rotate token' }));
    expect(await screen.findByText('Could not rotate the token.')).toBeInTheDocument();
  });

  it('builds the sample URL for a portal without modules', async () => {
    mockApi({ [`GET ${TECH}/table-token`]: { hasToken: false, createdAt: null, lastUsedAt: null } });
    renderPage(<TableApi />, { ...options(), definition: { ...definition, modules: [] } });
    expect(await screen.findByText(/\/api\/tech\/table\/acme\/issues\?token=<your token>/)).toBeInTheDocument();
  });
});

describe('Settings, build messages', () => {
  it('has a tab for the Slack channel, read only for members', async () => {
    mockApi({ [`GET ${TECH}/settings`]: { settings, canManage: false }, [`GET ${TECH}/builds/channels`]: { team: 'Acme', channels: [] }, [`GET ${TECH}/builds`]: { settings: settings.builds, events: [], posts: [] } });
    renderPage(<Settings title="Settings" />, options(member));
    await userEvent.click(await screen.findByRole('tab', { name: 'Build messages' }));
    expect(await screen.findByText('Build and release messages')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
  });
});
