import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, owner, PROJECTS, stressSettings } from './fixtures.ts';
import { StressSettings } from './StressSettings.tsx';

const open = () => renderPage(<StressSettings title="Stress test settings" />, { definition, session: owner });
const GET = `GET ${API}/stress/settings`;
const PUT = `PUT ${API}/stress/settings`;
const write = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });

describe('Stress test settings', () => {
  it('saves the host and the limits', async () => {
    const api = mockApi({ ...PROJECTS, [GET]: stressSettings, [PUT]: { ...stressSettings, version: 3 } });
    open();
    expect(await screen.findByText(/Changed .* by root@dashapp.cloud/)).toBeInTheDocument();
    write('Staging host', 'api.staging.example.com');
    write('Most users at once', '80');
    write('Longest run (seconds)', '300');
    write('Stop when this many percent fail', '25');
    write('Stop when the server is this full (percent)', '80');
    write('Workflow file', 'load.yml');
    await userEvent.click(screen.getByRole('switch', { name: 'Allow stress tests' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(PUT)[0]?.body).toEqual({
      version: 2,
      settings: { ...stressSettings.settings, enabled: false, allowedHost: 'api.staging.example.com', maxUsers: 80, maxDurationSeconds: 300, abortErrorPercent: 25, stopServerPercent: 80, workflow: 'load.yml' },
    });
    await waitFor(() => expect(api.to(GET)).toHaveLength(2));
  });

  it('allows a staging host only, and limits that make sense', async () => {
    const api = mockApi({ ...PROJECTS, [GET]: stressSettings, [PUT]: stressSettings });
    open();
    await screen.findByText(/Changed/);
    write('Staging host', 'app.example.com');
    write('Most users at once', '0');
    write('Longest run (seconds)', '5');
    write('Stop when this many percent fail', '101');
    write('Repository', 'acme');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Write a staging host only, like staging.example.com: one with a label called staging.')).toBeInTheDocument();
    expect(screen.getByText('Use 1 to 100,000 users.')).toBeInTheDocument();
    expect(screen.getByText('Use 10 to 7,200 seconds.')).toBeInTheDocument();
    expect(screen.getByText('Use a percentage from 0 to 100.')).toBeInTheDocument();
    expect(screen.getByText('Write the repository like owner/name.')).toBeInTheDocument();
    write('Staging host', 'not a host');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Write a staging host only, like staging.example.com.')).toBeInTheDocument();
    expect(api.to(PUT)).toHaveLength(0);
  });

  it('asks for the whole setup before the switch is on', async () => {
    const api = mockApi({ ...PROJECTS, [GET]: { ...stressSettings, settings: { ...stressSettings.settings, enabled: false, allowedHost: '' } }, [PUT]: stressSettings });
    open();
    await screen.findByText(/Changed/);
    await userEvent.click(screen.getByRole('switch', { name: 'Allow stress tests' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Choose the project, repository, workflow and staging host before switching it on.')).toBeInTheDocument();
    expect(api.to(PUT)).toHaveLength(0);
  });

  it('says when someone else saved first, and when the settings cannot be read', async () => {
    const api = mockApi({ ...PROJECTS, [GET]: stressSettings, [PUT]: { status: 409, body: { error: 'Someone else changed the settings.' } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Someone else changed the settings.')).toBeInTheDocument();
    api.set(PUT, { status: 500, body: { error: 'Try later.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Try later.')).toBeInTheDocument();
  });

  it('shows why the settings cannot be read', async () => {
    mockApi({ ...PROJECTS, [GET]: { status: 403, body: { error: 'Only the platform team can read the stress test settings.' } } });
    open();
    expect(await screen.findByText('Only the platform team can read the stress test settings.')).toBeInTheDocument();
  });
});
