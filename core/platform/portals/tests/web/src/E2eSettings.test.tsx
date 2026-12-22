import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { E2eSettings } from './E2eSettings.tsx';
import { API, definition, e2eSettings, owner, PROJECTS } from './fixtures.ts';

const open = () => renderPage(<E2eSettings title="End to end settings" />, { definition, session: owner });
const GET = `GET ${API}/e2e/settings`;
const PUT = `PUT ${API}/e2e/settings`;
const CHANNELS = `GET ${API}/e2e/channels`;
const write = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const workspace = { team: 'Acme', channels: [{ id: 'C01OTHER99', name: 'ops' }, { id: 'C01BUILDS', name: 'builds' }] };
const saved = { ...e2eSettings, version: 2 };

describe('End to end settings', () => {
  it('saves what was changed, with the name of the chosen channel', async () => {
    const api = mockApi({ ...PROJECTS, [GET]: e2eSettings, [PUT]: saved, [CHANNELS]: workspace });
    open();
    expect(await screen.findByText(/Changed .* by root@dashapp.cloud/)).toBeInTheDocument();
    expect(screen.getByLabelText('Repository')).toHaveValue('acme/web');
    write('Repository', 'acme/site');
    write('Workflow file', 'staging.yml');
    write('Branch or tag', 'staging');
    write('Suites', 'login, cart ,');
    write('Time (UTC)', '03:30');
    write('Longest a run may take (minutes)', '60');
    await userEvent.click(screen.getByRole('switch', { name: 'Start a run by itself' }));
    await userEvent.click(screen.getByRole('switch', { name: 'Clear the held messages of the test accounts when the run ends' }));
    await userEvent.click(screen.getByRole('button', { name: 'Load channels' }));
    await userEvent.click(screen.getByRole('combobox', { name: 'Channel' }));
    await userEvent.click(await screen.findByRole('option', { name: '#ops' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(PUT)[0]?.body).toEqual({
      version: 1,
      settings: {
        ...e2eSettings.settings, repo: 'acme/site', workflow: 'staging.yml', ref: 'staging', suites: ['login', 'cart'], timeOfDay: '03:30', safetyMinutes: 60, schedule: true, purgeAfter: true,
        slackChannel: 'C01OTHER99', slackChannelName: 'ops',
      },
    });
    await waitFor(() => expect(api.to(GET)).toHaveLength(2));
  });

  it('keeps the name of the channel that was chosen before, and sends none when there is none', async () => {
    const api = mockApi({ ...PROJECTS, [GET]: e2eSettings, [PUT]: saved });
    open();
    await screen.findByText(/Changed/);
    api.set(GET, { ...e2eSettings, version: 3, settings: { ...e2eSettings.settings, alert: false, slackChannel: '', slackChannelName: '' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(PUT)[0]?.body).toMatchObject({ settings: { slackChannel: 'C01BUILDS', slackChannelName: 'builds' } });
    expect(screen.queryByRole('option')).not.toBeInTheDocument();

    await userEvent.click(await screen.findByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(PUT)).toHaveLength(2));
    expect(api.to(PUT)[1]?.body).toMatchObject({ settings: { slackChannel: '', slackChannelName: '' } });
  });

  it('shows the saved channel by its id when its name was never kept', async () => {
    mockApi({ ...PROJECTS, [GET]: { ...e2eSettings, settings: { ...e2eSettings.settings, slackChannelName: '' } } });
    open();
    await userEvent.click(await screen.findByRole('combobox', { name: 'Channel' }));
    expect(await screen.findByRole('option', { name: '#C01BUILDS' })).toBeInTheDocument();
  });

  it('says what is wrong beside the field', async () => {
    const api = mockApi({ ...PROJECTS, [GET]: e2eSettings, [PUT]: saved });
    open();
    await screen.findByText(/Changed/);
    write('Repository', 'acme');
    write('Workflow file', 'a b');
    write('Branch or tag', 'a..b');
    write('Time (UTC)', '7pm');
    write('Longest a run may take (minutes)', '5');
    write('Test accounts\' email domain', 'not a domain');
    write('Test accounts\' phone number', '12');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Write the repository like owner/name.')).toBeInTheDocument();
    expect(screen.getByText("Write the workflow's file name, like e2e.yml.")).toBeInTheDocument();
    expect(screen.getByText('Write a branch or tag, like main.')).toBeInTheDocument();
    expect(screen.getByText('Write the time like 02:30.')).toBeInTheDocument();
    expect(screen.getByText('Use 10 to 720 minutes.')).toBeInTheDocument();
    expect(screen.getByText('Write the domain only, like example.com.')).toBeInTheDocument();
    expect(screen.getByText('Write the number with its country code, like +15550100.')).toBeInTheDocument();
    expect(api.to(PUT)).toHaveLength(0);
  });

  it('asks for what a switch needs before it is turned on', async () => {
    const api = mockApi({ ...PROJECTS, [GET]: { ...e2eSettings, settings: { ...e2eSettings.settings, project: '', alert: false, slackChannel: '', slackChannelName: '', testDomain: '' } }, [PUT]: saved });
    open();
    await screen.findByText(/Changed/);
    await userEvent.click(screen.getByRole('switch', { name: 'Start a run by itself' }));
    await userEvent.click(screen.getByRole('switch', { name: 'Clear the held messages of the test accounts when the run ends' }));
    await userEvent.click(screen.getByRole('switch', { name: 'Tell a Slack channel when a run fails or gives no results' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Choose the project, repository and workflow before it runs by itself.')).toBeInTheDocument();
    expect(screen.getByText('Say which test accounts to clear: their domain or phone number.')).toBeInTheDocument();
    expect(screen.getByText('Choose the channel to tell.')).toBeInTheDocument();
    expect(api.to(PUT)).toHaveLength(0);
  });

  it('shows what the server refuses, and offers to reload after a conflict', async () => {
    const api = mockApi({ ...PROJECTS, [GET]: e2eSettings, [PUT]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { project: 'Choose a project of this organization.' } } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Choose a project of this organization.')).toBeInTheDocument();
    api.set(PUT, { status: 409, body: { error: 'Someone else changed the settings.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Reload' }));
    await waitFor(() => expect(api.to(GET)).toHaveLength(2));
  });

  it('says when the channels cannot be read', async () => {
    mockApi({ ...PROJECTS, [GET]: e2eSettings, [CHANNELS]: { status: 502, body: { error: 'Slack is not connected.' } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Load channels' }));
    expect(await screen.findByText('Slack is not connected.')).toBeInTheDocument();
  });

  it('says when the settings cannot be read', async () => {
    mockApi({ ...PROJECTS, [GET]: { status: 403, body: { error: 'Only the platform team can read the end to end settings.' } } });
    open();
    expect(await screen.findByText('Only the platform team can read the end to end settings.')).toBeInTheDocument();
  });
});
