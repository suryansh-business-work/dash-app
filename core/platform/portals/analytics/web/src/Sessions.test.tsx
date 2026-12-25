import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SessionItem } from './api.ts';
import { API, event, eventList, profile, show, toast, unknownOrigin, window2 } from './fixtures.ts';
import { describeEvent } from './format.ts';
import { Sessions } from './Sessions.tsx';

// jsdom has no canvas for a chart to draw itself again on; its figures are tested through the table beside it.
vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const ev = (over: Parameters<typeof event>[0]) => event({ name: 'screen_view', screenName: '', ...over });
const session: SessionItem = { ...unknownOrigin, sessionId: 's1', userId: null, deviceId: 'dev-123456789', actor: 'd:dev-123456789', platform: 'ios', appVersion: '2.1', osVersion: '', deviceType: '', startedAt: '2026-12-02T10:00:00Z', endedAt: '2026-12-02T10:05:00Z', timeMs: 300_000, events: 4, screenViews: 2, clicks: 1, errors: 0, frustrations: 0, entryScreen: 'Home', exitScreen: 'Checkout' };

describe('describeEvent', () => {
  it('words screens, clicks and other events', () => {
    expect(describeEvent(ev({ screenName: 'Checkout', previousScreen: 'Home' }))).toBe('Opened Checkout from Home');
    expect(describeEvent(ev({ name: 'element_click', elementName: 'Pay', screenName: 'Checkout' }))).toBe('Clicked Pay on Checkout');
    expect(describeEvent(ev({ name: 'sign_up' }))).toBe('sign up');
    expect(describeEvent(ev({}))).toBe('Opened a screen');
    expect(describeEvent(ev({ name: 'element_click', elementId: 'pay-button' }))).toBe('Clicked pay-button');
    expect(describeEvent(ev({ name: 'element_click' }))).toBe('Clicked an element');
  });
});

describe('Sessions', () => {
  it('lists visits, and follows one screen by screen', async () => {
    const told = { ...session, channel: 'email', source: 'newsletter', campaign: 'winter', country: 'IN', deviceType: 'mobile', os: 'iOS', errors: 2, frustrations: 1 };
    mockApi({
      [`GET ${API}/sessions`]: { window: window2, total: 1, sessions: [told] },
      [`GET ${API}/sessions/s1`]: { session: told, events: [ev({ screenName: 'Home' }), ev({ name: 'element_click', elementName: 'Pay', screenName: 'Home' })] },
    });
    show(<Sessions title="Sessions" />);
    expect(await screen.findByText('Visitor dev-1234')).toBeInTheDocument();
    expect(screen.getByText('5 min')).toBeInTheDocument();
    await userEvent.click(screen.getByText('Home → Checkout'));
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('Clicked Pay on Home')).toBeInTheDocument();
    expect(within(dialog).getByText('Email · newsletter · winter')).toBeInTheDocument();
    expect(within(dialog).getByText('Mobile · iOS')).toBeInTheDocument();
    expect(within(dialog).getByText('India')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('makes a test case out of a visit', async () => {
    const landed = { ...session, platform: 'web', landing: '/shop' };
    const visit = { session: landed, events: [ev({ screenName: 'Shop' }), ev({ name: 'element_click', elementName: 'Pay' }), ev({ name: 'app_crash' })] };
    const api = mockApi({ [`GET ${API}/sessions`]: { window: window2, total: 1, sessions: [landed] }, [`GET ${API}/sessions/s1`]: visit });
    const written: string[] = [];
    const write = vi.fn((text: string) => { written.push(text); return Promise.resolve(); });
    const open = async () => {
      await userEvent.click(await screen.findByText('Home → Checkout'));
      await userEvent.click(await screen.findByRole('button', { name: 'Make a test case' }));
    };
    const user = userEvent.setup();
    vi.spyOn(navigator.clipboard, 'writeText').mockImplementation(write);
    show(<Sessions title="Sessions" />);
    await open();
    expect(screen.getByText('90% exact.')).toBeInTheDocument();
    expect(screen.getByText('(found by its words only)')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Copy the test' }));
    await toast('The draft test is copied.');
    write.mockImplementation(() => Promise.reject(new Error('no')));
    await user.click(screen.getByRole('button', { name: 'Copy the steps' }));
    await toast('It could not be copied. Select the text instead.');
    expect(written[0]).toContain('page.goto("/shop")');
    await user.click(screen.getByRole('button', { name: 'Back to the timeline' }));
    expect(screen.getByRole('table', { name: 'Timeline' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Close' }));

    api.set(`GET ${API}/sessions/s1`, { session: { ...landed, platform: 'ios' }, events: [ev({ screenName: 'Shop' })] });
    await open();
    expect(screen.getByText('A draft test is made for visits to a website only.')).toBeInTheDocument();
    expect(screen.getByText(/^Nothing went wrong|Nothing went wrong/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Close' }));
    api.set(`GET ${API}/sessions/s1`, { session: landed, events: [] });
    await open();
    expect(screen.getByText('This visit has no steps to repeat.')).toBeInTheDocument();
  });

  it('opens the person behind a visit', async () => {
    const api = mockApi({
      [`GET ${API}/sessions`]: { window: window2, total: 1, sessions: [session] },
      [`GET ${API}/sessions/s1`]: { session, events: [] },
    });
    show(<Sessions title="Sessions" />);
    await userEvent.click(await screen.findByText('Home → Checkout'));
    await userEvent.click(await screen.findByRole('button', { name: 'Visitor dev-1234' }));
    expect(await screen.findByRole('dialog', { name: 'Visitor dev-1234' })).toBeInTheDocument();
    expect(api.calls.at(-1)?.path).toBe(`${API}/users/${encodeURIComponent('d:dev-123456789')}`);
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('loads the visits again after the data of a person is deleted', async () => {
    const who = encodeURIComponent('d:dev-123456789');
    const api = mockApi({
      [`GET ${API}/sessions`]: { window: window2, total: 1, sessions: [session] },
      [`GET ${API}/sessions/s1`]: { session, events: [] },
      [`GET ${API}/users/${who}`]: profile,
      [`GET ${API}/event-list`]: eventList([]),
      [`GET ${API}/person-data`]: { person: 'd:dev-123456789', events: 4, sessions: 1, devices: 1 },
      [`POST ${API}/person-data/delete`]: { person: 'd:dev-123456789', events: 4, sessions: 1 },
    });
    show(<Sessions title="Sessions" />);
    await userEvent.click(await screen.findByText('Home → Checkout'));
    await userEvent.click(await screen.findByRole('button', { name: 'Visitor dev-1234' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete this person’s data' }));
    await screen.findByText('4 events and 1 visits from 1 devices.');
    await userEvent.type(screen.getByRole('textbox', { name: /Reason/ }), 'Asked to be forgotten');
    const before = api.to(`GET ${API}/sessions`).length;
    await userEvent.click(screen.getByRole('button', { name: 'Delete for good' }));
    await toast('The tracking data of Visitor dev-1234 is deleted.');
    await waitFor(() => expect(api.to(`GET ${API}/sessions`)).toHaveLength(before + 1));
  });

  it('asks the server for one page, and for the visits where something went wrong', async () => {
    const api = mockApi({ [`GET ${API}/sessions`]: { window: window2, total: 0, sessions: [] } });
    show(<Sessions title="Sessions" />);
    expect(await screen.findByText('No sessions in this period.')).toBeInTheDocument();
    expect(api.calls.at(-1)?.query.get('page')).toBe('1');
    await userEvent.click(screen.getByRole('combobox', { name: 'Show' }));
    await userEvent.click(screen.getByRole('option', { name: 'Frustration' }));
    expect(await screen.findByText('No visit had this problem.')).toBeInTheDocument();
    await waitFor(() => expect(api.calls.at(-1)?.query.get('problem')).toBe('frustration'));
  });

  it('writes dashes for what a visit did not send', async () => {
    const bare = { ...session, platform: '', appVersion: '', entryScreen: '', exitScreen: '' };
    mockApi({ [`GET ${API}/sessions`]: { window: window2, total: 1, sessions: [bare] }, [`GET ${API}/sessions/s1`]: { session: bare, events: [] } });
    show(<Sessions title="Sessions" />);
    await userEvent.click(await screen.findByText('— → —'));
    expect(await within(await screen.findByRole('dialog')).findByText('Platform')).toBeInTheDocument();
  });
});
