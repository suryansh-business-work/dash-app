import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { Settings as Values } from './api.ts';
import { admin, API, fill, member } from './fixtures.ts';
import { Settings } from './Settings.tsx';

const READ = `GET ${API}/flow-settings`;
const SAVE = `PUT ${API}/flow-settings`;
const settings = (over: Partial<Values> = {}): Values => ({
  paused: false, pausedBy: '', pausedAt: null, maxParallelRuns: 5, maxRunsPerDay: 500, maxStepsPerRun: 200, maxTokensPerRun: 50000, approvalHours: 72, retentionDays: 90,
  notifyApprovals: true, notifyFailures: true, askFirst: ['finance'], blocked: [], allowedHosts: [], aiModel: '', version: 1, ...over,
});
function show(answer: unknown, routes: Record<string, unknown> = {}, session = admin) {
  const api = mockApi({ [READ]: answer, ...routes });
  renderPage(<Settings title="Settings" />, { session });
  return api;
}

describe('settings', () => {
  it('are changed and saved', async () => {
    const api = show({ settings: settings(), mayEdit: true }, { [SAVE]: { ok: true } });
    expect(await screen.findByRole('button', { name: 'Save' })).toBeDisabled();
    fill('Runs in 24 hours', '100');
    fill('Ask before changing', 'finance\nhr');
    fill('AI model', 'small-1');
    await userEvent.click(screen.getByRole('switch', { name: /asks them something/ }));
    await userEvent.click(screen.getByRole('switch', { name: /on its own fails/ }));
    api.set(READ, { settings: settings({ version: 2, maxRunsPerDay: 100 }), mayEdit: true });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled());
    expect(api.to(SAVE)[0].body).toMatchObject({ maxRunsPerDay: 100, askFirst: ['finance', 'hr'], aiModel: 'small-1', notifyApprovals: false, notifyFailures: false, version: 1 });
    expect(screen.getByText('Saved')).toBeInTheDocument();
  });

  it('say what is wrong', async () => {
    const api = show({ settings: settings(), mayEdit: true }, { [SAVE]: { status: 422, body: { error: 'Check the fields.', fields: { blocked: 'No such portal.' } } } });
    fill(await screen.findByLabelText('Runs in 24 hours').then(() => 'Runs in 24 hours'), '0');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText(/^Enter a whole number from 1 to 1/)).toBeInTheDocument();
    expect(api.to(SAVE)).toHaveLength(0);
    fill('Runs in 24 hours', '10');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('No such portal.')).toBeInTheDocument();
    api.set(SAVE, () => { throw new TypeError('Offline'); });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByText('No such portal.')).not.toBeInTheDocument());
  });

  it('are only to read for members', async () => {
    show({ settings: settings(), mayEdit: false }, {}, member);
    expect(await screen.findByLabelText('Runs in 24 hours')).toBeDisabled();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });

  it('say when they cannot be read', async () => {
    const api = show({ status: 500, body: { error: 'Broken' } });
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    api.set(READ, { settings: settings(), mayEdit: true });
    await userEvent.click(screen.getByRole('button', { name: /again|retry/i }));
    expect(await screen.findByText('Limits')).toBeInTheDocument();
  });
});

describe('everything', () => {
  it('is paused after a question, and resumed', async () => {
    const [pause, resume] = [`POST ${API}/flow-settings/pause-all`, `POST ${API}/flow-settings/resume-all`];
    const api = show({ settings: settings(), mayEdit: true }, { [pause]: { ok: true }, [resume]: { ok: true } });
    const ask = async (answer: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Pause everything' }));
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await ask('Cancel');
    expect(api.to(pause)).toHaveLength(0);
    api.set(READ, { settings: settings({ paused: true, pausedBy: 'dev@acme.com', pausedAt: '2026-12-02T10:00:00Z', version: 2 }), mayEdit: true });
    await ask('Pause everything');
    expect(await screen.findByText(/Every workflow is paused since .* by dev@acme.com/)).toBeInTheDocument();
    api.set(READ, { settings: settings({ version: 3 }), mayEdit: true });
    await userEvent.click(screen.getByRole('button', { name: 'Resume everything' }));
    expect(await screen.findByRole('button', { name: 'Pause everything' })).toBeInTheDocument();
    expect(api.to(resume)).toHaveLength(1);
  });

  it('shows members that it is paused', async () => {
    show({ settings: settings({ paused: true, pausedBy: 'dev@acme.com' }), mayEdit: false }, {}, member);
    expect(await screen.findByText('Every workflow is paused by dev@acme.com.')).toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });
});
