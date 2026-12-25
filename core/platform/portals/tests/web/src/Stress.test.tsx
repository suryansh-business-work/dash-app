import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { API, definition, owner, stressLive, stressRun, stressRuns } from './fixtures.ts';
import { Stress } from './Stress.tsx';

// No canvas here: the figures and their tables are what is looked at.
vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const open = (path = '/o/acme') => renderPage(<Stress title="Stress tests" />, { definition, session: owner, path });
const LIST = `GET ${API}/stress/runs`;
const START = `POST ${API}/stress/runs`;
const LIVE = (id = 's1') => `GET ${API}/stress/runs/${id}`;
const STOP = (id = 's1') => `POST ${API}/stress/runs/${id}/stop`;
const write = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });

afterEach(() => vi.useRealTimers());

describe('Stress tests', () => {
  it('starts a test within the limits and then follows it', async () => {
    const api = mockApi({ [LIST]: stressRuns({ items: [] }), [START]: stressRun({ status: 'queued' }, 's9'), [LIVE('s9')]: stressLive({ run: stressRun({ status: 'queued' }, 's9') }) });
    open();
    expect(await screen.findByText('No stress test was started yet.')).toBeInTheDocument();
    expect(screen.getByLabelText('Address to load')).toHaveValue('https://staging.example.com/');
    write('Users', '20');
    write('Duration (seconds)', '60');
    write('Ramp (seconds)', '10');
    write('Address to load', 'https://api.staging.example.com/health');
    await userEvent.click(screen.getByRole('button', { name: 'Start stress test' }));
    expect(await screen.findByText('The stress test is queued. Its runner picks it up in a moment.')).toBeInTheDocument();
    expect(api.to(START)[0]?.body).toEqual({ scenario: 'load', users: 20, durationSeconds: 60, rampSeconds: 10, target: 'https://api.staging.example.com/health' });
    expect((await screen.findAllByText('Requests per second')).length).toBeGreaterThan(0);
    expect(api.to(LIVE('s9'))).toHaveLength(1);
    expect(api.to(LIST)).toHaveLength(2);
  });

  it('keeps the limits on the form too, and shows what the server refuses', async () => {
    const api = mockApi({ [LIST]: stressRuns({ items: [] }), [START]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { target: 'Only https addresses on staging.example.com can be loaded.' } } } });
    open();
    await screen.findByLabelText('Users');
    write('Users', '51');
    write('Duration (seconds)', '121');
    write('Ramp (seconds)', '200');
    write('Address to load', 'https://example.com/');
    await userEvent.click(screen.getByRole('button', { name: 'Start stress test' }));
    expect(await screen.findByText('Use 1 to 50 users.')).toBeInTheDocument();
    expect(screen.getByText('Use 10 to 120 seconds.')).toBeInTheDocument();
    expect(screen.getByText('The ramp cannot be longer than the run.')).toBeInTheDocument();
    expect(screen.getByText('Only https addresses on staging.example.com can be loaded.')).toBeInTheDocument();
    expect(api.to(START)).toHaveLength(0);
    write('Users', '5');
    write('Duration (seconds)', '30');
    write('Ramp (seconds)', '5');
    write('Address to load', 'https://staging.example.com/');
    await userEvent.click(screen.getByRole('button', { name: 'Start stress test' }));
    await screen.findAllByText('Only https addresses on staging.example.com can be loaded.');
    expect(api.to(START)).toHaveLength(1);
  });

  it('says that stress tests are off, and offers no form', async () => {
    mockApi({ [LIST]: stressRuns({ enabled: false }) });
    open();
    expect(await screen.findByText(/Stress tests are switched off/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Stress test settings' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Start stress test' })).not.toBeInTheDocument();
  });

  it('lists the tests and watches the one that is chosen', async () => {
    const api = mockApi({
      [LIST]: stressRuns({ items: [stressRun({ status: 'completed', errorRate: 0.5 }), stressRun({ status: 'timed-out', errorRate: null, scenario: 'unknown-one' }, 's2')] }),
      [LIVE('s2')]: stressLive({ run: stressRun({ status: 'timed-out', message: 'No runner picked this stress test up.' }, 's2'), live: false, samples: [] }),
    });
    open();
    expect(await screen.findByText('Completed')).toBeInTheDocument();
    expect(screen.getByText('Timed out')).toBeInTheDocument();
    expect(screen.getByText('unknown-one')).toBeInTheDocument();
    const rows = screen.getAllByRole('row');
    await userEvent.click(within(rows[2]!).getByRole('button', { name: 'Watch' }));
    expect(await screen.findByText('No runner picked this stress test up.')).toBeInTheDocument();
    expect(screen.getByText('No report came in yet.')).toBeInTheDocument();
    expect(screen.getByText('Over')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Stop' })).not.toBeInTheDocument();
    expect(api.to(LIVE('s2'))).toHaveLength(1);
  });

  it('shows a test that is on, report by report, and stops it', async () => {
    const api = mockApi({ [LIST]: stressRuns(), [LIVE()]: stressLive(), [STOP()]: stressRun({ status: 'stopping' }) });
    open('/o/acme?stress=s1');
    expect(await screen.findByText('Updates by itself')).toBeInTheDocument();
    expect(screen.getByText('of 20')).toBeInTheDocument();
    expect(screen.getByText('5 errors')).toBeInTheDocument();
    expect(screen.getAllByText('220 ms').length).toBeGreaterThan(1);
    expect(screen.getAllByText('80.5').length).toBeGreaterThan(0);
    await userEvent.click(screen.getByRole('button', { name: 'Stop' }));
    expect(await screen.findByText('Stopping: the runner stops at its next report.')).toBeInTheDocument();
    expect(api.to(STOP())).toHaveLength(1);
    expect(api.to(LIVE())).toHaveLength(2);
  });

  it('shows a finished test as done, and zero for a figure nobody sent', async () => {
    mockApi({ [LIST]: stressRuns(), [LIVE()]: stressLive({ live: false, run: stressRun({ status: 'completed', message: 'All went well.', peakUsers: undefined, errorRate: undefined }) }) });
    open('/o/acme?stress=s1');
    expect(await screen.findByText('All went well.')).toBeInTheDocument();
    expect(screen.getAllByText('—')[0]).toBeInTheDocument();
  });

  it('asks again by itself while a test is on', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const api = mockApi({ [LIST]: stressRuns(), [LIVE()]: stressLive() });
    open('/o/acme?stress=s1');
    expect(await screen.findByText('Updates by itself')).toBeInTheDocument();
    await act(async () => { await vi.advanceTimersByTimeAsync(3200); });
    expect(api.to(LIVE()).length).toBeGreaterThan(1);
    expect(api.to(LIST).length).toBeGreaterThan(1);
  });

  it('says when a test cannot be read', async () => {
    mockApi({ [LIST]: stressRuns(), [LIVE('x')]: { status: 404, body: { error: 'Stress test not found.' } } });
    open('/o/acme?stress=x');
    expect(await screen.findByText('Stress test not found.')).toBeInTheDocument();
  });

  it('says why the list cannot be read', async () => {
    mockApi({ [LIST]: { status: 403, body: { error: 'Only the platform team can see the stress tests.' } } });
    open();
    expect(await screen.findByText('Only the platform team can see the stress tests.')).toBeInTheDocument();
  });
});
