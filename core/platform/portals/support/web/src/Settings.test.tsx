import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { agent, API, owner, settings } from './fixtures.ts';
import { chatTag, Settings } from './Settings.tsx';

describe('Support settings', () => {
  it('is read-only for members', async () => {
    mockApi({ [`GET ${API}/settings`]: settings });
    renderPage(<Settings title="Settings" />, { session: agent });
    expect(await screen.findByText('Only owners and admins change these settings.')).toBeInTheDocument();
    expect(screen.getByLabelText('Urgent')).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Save settings' })).not.toBeInTheDocument();
  });

  it('checks the numbers, then saves with a new category', async () => {
    const api = mockApi({ [`GET ${API}/settings`]: { ...settings, canEdit: true }, [`PUT ${API}/settings`]: { ...settings, canEdit: true } });
    renderPage(<Settings title="Settings" />, { session: owner });
    const urgent = await screen.findByLabelText('Urgent');
    await userEvent.clear(urgent);
    await userEvent.type(urgent, '0');
    const shortest = screen.getByLabelText('Shortest video (seconds)');
    await userEvent.clear(shortest);
    await userEvent.type(shortest, '901');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Use more than 0 and at most 720 hours')).toBeInTheDocument();
    expect(screen.getByText('Use a whole number from 0 to 900')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/settings`)).toHaveLength(0);
    await userEvent.clear(urgent);
    await userEvent.type(urgent, '2');
    await userEvent.clear(shortest);
    await userEvent.type(shortest, '5');
    await userEvent.click(screen.getByRole('button', { name: 'Add category' }));
    await userEvent.type(screen.getByLabelText('Category 4'), 'Payments');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    const body = api.to(`PUT ${API}/settings`)[0]?.body as Record<string, unknown>;
    expect(body).toMatchObject({ slaUrgentHours: 2, reopenDays: 3, utcOffsetMinutes: 330, problemMinLength: 10, learningMinSeconds: 5, learningMaxSeconds: 900, learningInsights: true });
    expect(body.problemCategories).toEqual([
      { key: 'BUG', label: 'Bug', active: true, sortOrder: 0 },
      { key: 'IDEA', label: 'Idea', active: true, sortOrder: 1 },
      { key: 'OLD', label: 'Old', active: false, sortOrder: 2 },
      { label: 'Payments', active: true, sortOrder: 3 },
    ]);
  });

  it('keeps the time to resolve, and which priorities have no promise', async () => {
    const api = mockApi({ [`GET ${API}/settings`]: { ...settings, canEdit: true }, [`PUT ${API}/settings`]: { ...settings, canEdit: true } });
    renderPage(<Settings title="Settings" />, { session: owner });
    const high = await screen.findByLabelText('Resolve high');
    fireEvent.change(high, { target: { value: '2161' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Use more than 0 and at most 2160 hours')).toBeInTheDocument();
    fireEvent.change(high, { target: { value: '12' } });
    await userEvent.click(screen.getByLabelText('Low tickets'));
    await userEvent.click(screen.getByLabelText('Tell the team before and after a time is missed'));
    await userEvent.click(screen.getByLabelText('Escalate a late ticket once by itself'));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/settings`)[0]?.body).toMatchObject({ resolveUrgentHours: 8, resolveHighHours: 12, slaOff: ['low'], slaWarnings: false, slaEscalate: false });
  });

  it('keeps when AI steps in and when a quiet chat closes', async () => {
    const chat = { ...settings, canEdit: true, publicHelp: true, helpExtras: ['chat'] };
    const api = mockApi({ [`GET ${API}/settings`]: chat, [`PUT ${API}/settings`]: chat });
    renderPage(<Settings title="Settings" />, { session: owner });
    const after = await screen.findByLabelText('AI answers when nobody does (seconds)');
    fireEvent.change(after, { target: { value: '10' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Use 0 for never, or a whole number from 30 to 3600')).toBeInTheDocument();
    fireEvent.change(after, { target: { value: '60' } });
    await userEvent.click(screen.getByLabelText('Email a closed chat to its visitor'));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/settings`)[0]?.body).toMatchObject({ chatAiAfter: 60, chatIdleMinutes: 0, chatTranscript: true });
  });

  it('keeps who takes chats', async () => {
    const chat = { ...settings, canEdit: true, publicHelp: true, helpExtras: ['chat'], chatAgents: ['kim@acme.com'] };
    const staff = [{ email: 'sam@acme.com', name: 'Sam Rao', role: 'member' }, { email: 'kim@acme.com', name: 'Kim', role: 'member' }];
    const api = mockApi({ [`GET ${API}/settings`]: chat, [`PUT ${API}/settings`]: chat, 'GET /api/o/acme/staff': { items: staff } });
    renderPage(<Settings title="Settings" />, { session: owner });
    const box = await screen.findByLabelText('Add a colleague');
    for (const name of [/Kim/, /Sam Rao/]) {
      await userEvent.click(box);
      await userEvent.click(await screen.findByRole('option', { name }));
    }
    expect(screen.getAllByText('kim@acme.com')).toHaveLength(1);
    await userEvent.click(within(screen.getByText('kim@acme.com').parentElement!).getByTestId('CancelIcon'));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/settings`)[0]?.body).toMatchObject({ chatAgents: ['sam@acme.com'] });
  });

  it('shows who takes chats to members, without a way to change it', async () => {
    mockApi({ [`GET ${API}/settings`]: { ...settings, publicHelp: true, helpExtras: ['chat'], chatAgents: ['kim@acme.com'] } });
    renderPage(<Settings title="Settings" />, { session: agent });
    expect(await screen.findByText('kim@acme.com')).toBeInTheDocument();
    expect(screen.queryByTestId('CancelIcon')).not.toBeInTheDocument();
    expect(screen.getByLabelText('Add a colleague')).toBeDisabled();
  });

  it('keeps the opening hours of live chat', async () => {
    const chat = { ...settings, canEdit: true, publicHelp: true, helpExtras: ['chat'] };
    const api = mockApi({ [`GET ${API}/settings`]: chat, [`PUT ${API}/settings`]: chat });
    renderPage(<Settings title="Settings" />, { session: owner });
    expect(await screen.findByText('Live chat with visitors')).toBeInTheDocument();
    expect(screen.queryByLabelText('Monday from')).not.toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Opening hours'));
    expect(screen.getByLabelText('Time zone of the hours')).toHaveValue('Asia/Kolkata');
    expect(screen.getByLabelText('Sunday to')).toBeDisabled();
    await userEvent.click(screen.getByLabelText('Sunday'));
    fireEvent.change(screen.getByLabelText('Sunday to'), { target: { value: '' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Give every day a start and an end')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Sunday to'), { target: { value: '02:00' } });
    fireEvent.change(screen.getByLabelText('Offline message'), { target: { value: 'Back soon.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    const body = api.to(`PUT ${API}/settings`)[0]?.body as { chatDays: unknown[] };
    expect(body).toMatchObject({ chatHoursOn: true, chatZone: 'Asia/Kolkata', chatOffline: 'Back soon.' });
    expect(body.chatDays[6]).toEqual({ open: true, from: '09:00', to: '02:00' });
  });

  it('shows the server refusing a change', async () => {
    mockApi({
      [`GET ${API}/settings`]: { ...settings, canEdit: true },
      [`PUT ${API}/settings`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { learningFormats: 'Allow at least one video format' } } },
    });
    renderPage(<Settings title="Settings" />, { session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Allow at least one video format')).toBeInTheDocument();
    expect(screen.getByText('Check the highlighted fields.')).toBeInTheDocument();
  });

  it('shows when the settings cannot be loaded', async () => {
    mockApi({ [`GET ${API}/settings`]: { status: 500, body: { error: 'Settings are down' } } });
    renderPage(<Settings title="Settings" />, { session: owner });
    expect(await screen.findByText('Settings are down')).toBeInTheDocument();
  });

  it('keeps at least one category', async () => {
    const api = mockApi({ [`GET ${API}/settings`]: { ...settings, canEdit: true } });
    renderPage(<Settings title="Settings" />, { session: owner });
    await screen.findByLabelText('Category 1');
    for (let i = 0; i < 3; i++) await userEvent.click(screen.getAllByRole('button', { name: 'Remove' })[0]!);
    expect(screen.queryByLabelText('Category 1')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Keep at least one category')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/settings`)).toHaveLength(0);
  });

  it('sends every changed field, the formats in their order, and leaves out blank categories', async () => {
    const loose = { ...settings, canEdit: true, learning: { ...settings.learning, formats: ['mp4', 'webm'], vertical: undefined as unknown as boolean } };
    const api = mockApi({ [`GET ${API}/settings`]: loose, [`PUT ${API}/settings`]: { ...settings, canEdit: true } });
    renderPage(<Settings title="Settings" />, { session: owner });
    const vertical = await screen.findByLabelText('Videos must be vertical');
    expect(vertical).not.toBeChecked();
    await userEvent.click(vertical);
    await userEvent.click(screen.getByLabelText('Insights'));
    await userEvent.click(screen.getByLabelText('mov'));
    await userEvent.click(screen.getByLabelText('webm'));
    await userEvent.click(screen.getByLabelText('Allow screenshots'));
    await userEvent.click(screen.getAllByLabelText('Shown')[2]!);
    fireEvent.change(screen.getByLabelText('Question'), { target: { value: ' What broke? ' } });
    fireEvent.change(screen.getByLabelText('Hint under the message box'), { target: { value: ' Be specific. ' } });
    await userEvent.click(screen.getByRole('button', { name: 'Add category' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    const body = api.to(`PUT ${API}/settings`)[0]?.body as Record<string, unknown>;
    expect(body).toMatchObject({
      learningFormats: ['mp4', 'mov'], learningVertical: true, learningInsights: false, problemScreenshots: false, problemQuestion: 'What broke?', problemHint: 'Be specific.',
    });
    expect(body.problemCategories).toHaveLength(3);
    expect((body.problemCategories as Array<{ active: boolean }>)[2]?.active).toBe(true);
  });

  it('shows a network failure without field errors', async () => {
    mockApi({ [`GET ${API}/settings`]: { ...settings, canEdit: true }, [`PUT ${API}/settings`]: () => { throw new TypeError('Failed to fetch'); } });
    renderPage(<Settings title="Settings" />, { session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Failed to fetch')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save settings' })).toBeEnabled();
  });
});

describe('What customers get', () => {
  it('turns each part on, with a link to the help page once it is', async () => {
    const api = mockApi({ [`GET ${API}/settings`]: { ...settings, canEdit: true }, [`PUT ${API}/settings`]: { ...settings, publicHelp: true, canEdit: true } });
    renderPage(<Settings title="Settings" />, { session: owner });
    const help = await screen.findByLabelText('Public help page');
    expect(screen.queryByRole('link', { name: 'Open the help page' })).not.toBeInTheDocument();
    await userEvent.click(help);
    expect(screen.getByRole('link', { name: 'Open the help page' })).toHaveAttribute('href', '/help/acme');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/settings`)[0]?.body).toMatchObject({ publicHelp: true, customerWhatsapp: false, callbackAiCheck: false });
  });

  it('adds chat, tickets and urgent help to the help page, with the chat button for other sites', async () => {
    const api = mockApi({ [`GET ${API}/settings`]: { ...settings, publicHelp: true, canEdit: true }, [`PUT ${API}/settings`]: { ...settings, publicHelp: true, canEdit: true } });
    renderPage(<Settings title="Settings" />, { session: owner });
    await screen.findByText('The help page also offers');
    expect(screen.queryByText('Live chat with visitors')).not.toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Urgent help'));
    await userEvent.click(screen.getByLabelText('My tickets'));
    await userEvent.click(screen.getByLabelText('Live chat'));
    await userEvent.click(screen.getByLabelText('My tickets'));
    await userEvent.click(screen.getByLabelText('A small sum on the forms'));
    await userEvent.click(screen.getByLabelText('Learning videos'));
    expect(screen.getByText(chatTag(window.location.origin, 'acme'))).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('First line of the chat'), { target: { value: 'x'.repeat(301) } });
    await userEvent.click(screen.getByLabelText('AI answers chats first'));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Use at most 300 characters')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('First line of the chat'), { target: { value: ' Welcome! ' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/settings`)[0]?.body).toMatchObject({ helpExtras: ['chat', 'sos', 'learnings', 'sum'], chatAi: true, chatWelcome: 'Welcome!' });
  });

  it('writes the chat button for an organization', () => {
    expect(chatTag('https://support.test', 'acme')).toBe('<script defer src="https://support.test/chat.js" data-org="acme"></script>');
  });
});
