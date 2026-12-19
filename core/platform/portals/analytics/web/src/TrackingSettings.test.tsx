import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { TrackingSettings as Settings } from './api.ts';
import { API, member, show } from './fixtures.ts';
import { TrackingSettings, utcLabel } from './TrackingSettings.tsx';

const saved: Settings = { collecting: true, samplePercent: 100, excludedEvents: [], excludedPaths: ['/admin'], goalEvents: ['sign_up'], utcOffsetMinutes: null, retentionDays: null, visitRetentionDays: null, membersSeePeople: true, reasonToOpenPeople: false, keepNames: false };
const URL = `${API}/settings`;

async function choose(field: string, option: string) {
  await userEvent.click(screen.getByRole('combobox', { name: field }));
  await userEvent.click(screen.getByRole('option', { name: option }));
}
/** A question on its way out still hides the form behind it. */
const save = async () => userEvent.click(await screen.findByRole('button', { name: 'Save settings' }));

describe('TrackingSettings', () => {
  it('writes offsets as people know them', () => {
    expect([utcLabel(330), utcLabel(0), utcLabel(-210)]).toEqual(['UTC+05:30', 'UTC+00:00', 'UTC-03:30']);
  });

  it('saves what a manager chose, asking before older events are deleted', async () => {
    const api = mockApi({ [`GET ${URL}`]: saved, [`PUT ${URL}`]: saved });
    show(<TrackingSettings />);
    const goals = await screen.findByRole('textbox', { name: 'Goal events' });
    await userEvent.clear(goals);
    await userEvent.type(goals, 'purchase\n\n booking_made ');
    await userEvent.type(screen.getByRole('textbox', { name: 'Events to leave out' }), 'ping');
    const sample = screen.getByRole('textbox', { name: 'Visitors to track (%)' });
    await userEvent.clear(sample);
    await userEvent.type(sample, '50');
    await userEvent.click(screen.getByRole('switch', { name: /^Keep names/ }));
    await choose('Time zone of reports', 'UTC+05:30');
    await choose('Keep events for', '90 days');
    await save();
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Keep events for 90 days and visits for 90 days?' })).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`PUT ${URL}`)).toHaveLength(0);
    await save();
    await userEvent.click(await screen.findByRole('button', { name: 'Delete older events and visits' }));
    expect(await screen.findByText('Tracking settings saved')).toBeInTheDocument();
    expect(api.to(`PUT ${URL}`)[0]?.body).toEqual({ collecting: true, samplePercent: 50, excludedEvents: ['ping'], excludedPaths: ['/admin'], goalEvents: ['purchase', 'booking_made'], utcOffsetMinutes: 330, retentionDays: 90, visitRetentionDays: null, membersSeePeople: true, reasonToOpenPeople: false, keepNames: true });
  });

  it('asks before tracking stops, and needs no question to keep events longer', async () => {
    const api = mockApi({ [`GET ${URL}`]: { ...saved, retentionDays: 45, utcOffsetMinutes: 0 }, [`PUT ${URL}`]: saved });
    show(<TrackingSettings />);
    expect(await screen.findByRole('combobox', { name: 'Keep events for' })).toHaveTextContent('45 days');
    await choose('Keep events for', '1 year');
    await userEvent.click(screen.getByRole('switch', { name: 'Count visits and events' }));
    await save();
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Stop tracking?' })).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`PUT ${URL}`)).toHaveLength(0);
    await save();
    await userEvent.click(await screen.findByRole('button', { name: 'Stop tracking' }));
    await waitFor(() => expect(api.to(`PUT ${URL}`)[0]?.body).toMatchObject({ collecting: false, retentionDays: 365, utcOffsetMinutes: 0 }));
  });

  it('keeps visits longer or shorter than events', async () => {
    const api = mockApi({ [`GET ${URL}`]: { ...saved, retentionDays: 90 }, [`PUT ${URL}`]: saved });
    show(<TrackingSettings />);
    expect(await screen.findByRole('combobox', { name: 'Keep visits for' })).toHaveTextContent('As long as events');
    await choose('Keep visits for', 'Keep everything');
    await save();
    await waitFor(() => expect(api.to(`PUT ${URL}`)[0]?.body).toMatchObject({ retentionDays: 90, visitRetentionDays: 0 }));
    await choose('Keep visits for', '30 days');
    await save();
    const asked = within(await screen.findByRole('dialog', { name: 'Keep visits for 30 days?' }));
    expect(asked.getByText(/^Older visits are deleted for good/)).toBeInTheDocument();
    await userEvent.click(asked.getByRole('button', { name: 'Delete older visits' }));
    await waitFor(() => expect(api.to(`PUT ${URL}`)[1]?.body).toMatchObject({ visitRetentionDays: 30 }));
  });

  it('shows what the server refused, by field when it names one', async () => {
    const api = mockApi({ [`GET ${URL}`]: saved, [`PUT ${URL}`]: { status: 422, body: { error: 'Some fields need attention', fields: { samplePercent: 'Choose 1 to 100' } } } });
    show(<TrackingSettings />);
    const sample = await screen.findByRole('textbox', { name: 'Visitors to track (%)' });
    await userEvent.clear(sample);
    await userEvent.type(sample, 'all');
    await save();
    expect(await screen.findByText('Use 1 to 100 percent.')).toBeInTheDocument();
    expect(api.to(`PUT ${URL}`)).toHaveLength(0);
    await userEvent.clear(sample);
    await userEvent.type(sample, '7');
    await save();
    expect(await screen.findByText('Choose 1 to 100')).toBeInTheDocument();
    expect(screen.getByText('Some fields need attention')).toBeInTheDocument();
    expect(api.to(`PUT ${URL}`)[0]?.body).toMatchObject({ samplePercent: 7 });
    api.set(`PUT ${URL}`, { status: 500, body: { error: 'The store is away' } });
    await save();
    expect(await screen.findByText('The store is away')).toBeInTheDocument();
    expect(screen.queryByText('Choose 1 to 100')).not.toBeInTheDocument();
    api.set(`PUT ${URL}`, () => { throw new Error('The answer broke off'); });
    await save();
    await waitFor(() => expect(screen.queryByText('The store is away')).not.toBeInTheDocument());
    expect(await screen.findByRole('alert')).toBeInTheDocument();
  });

  it('only tells members how visits are tracked', async () => {
    const api = mockApi({ [`GET ${URL}`]: saved });
    const { unmount } = show(<TrackingSettings />, member);
    expect(await screen.findByText('On')).toBeInTheDocument();
    expect(screen.getAllByText('Keep everything')).toHaveLength(2);
    expect(screen.getByText('Each viewer’s own')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save settings' })).not.toBeInTheDocument();
    unmount();
    api.set(`GET ${URL}`, { ...saved, collecting: false, retentionDays: 45, utcOffsetMinutes: 330 });
    show(<TrackingSettings />, member);
    expect(await screen.findByText('Stopped')).toBeInTheDocument();
    expect(screen.getAllByText('45 days')).toHaveLength(2);
    expect(screen.getByText('UTC+05:30')).toBeInTheDocument();
  });
});
