import { mockApi, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, board, show, tile, toast, window2 } from './fixtures.ts';
import { DashAppUse, type OwnSettings } from './OwnUse.tsx';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const USE = `GET ${API}/dashapp-use`;
const SETTINGS = `PUT ${API}/dashapp-use/settings`;
const answer = (settings: Partial<OwnSettings> = {}, clicks = [{ portal: 'crm', page: '/deals', label: 'New deal', clicks: 4 }]) => ({
  window: window2, board: board([tile('dashapp-people', 'People', 3, 2)]), clicks, settings: { count: true, replay: false, replayDays: 30, ...settings }, all: false,
});

describe('DashAppUse', () => {
  it('shows who used DashApp and what was clicked most', async () => {
    mockApi({ [USE]: answer() });
    show(<DashAppUse title="DashApp use" />);
    expect(await screen.findByText('People')).toBeInTheDocument();
    const table = within(screen.getByRole('table', { name: 'Most clicked' }));
    expect(table.getByText('New deal')).toBeInTheDocument();
    expect(table.getByText('4')).toBeInTheDocument();
    expect(screen.queryByText(/Counting is off/)).not.toBeInTheDocument();
    expect(screen.queryByRole('switch', { name: 'Every organization' })).not.toBeInTheDocument();
  });

  it('says when counting is off and nothing was clicked', async () => {
    mockApi({ [USE]: answer({ count: false }, []) });
    show(<DashAppUse title="DashApp use" />);
    expect(await screen.findByText(/Counting is off/)).toBeInTheDocument();
    expect(screen.getByText('Nothing was clicked in this period.')).toBeInTheDocument();
  });

  it('lets a platform admin read every organization', async () => {
    const api = mockApi({ [USE]: answer() });
    show(<DashAppUse title="DashApp use" />, sessionAs('analytics', 'owner', 'asha@acme.com', true));
    await userEvent.click(await screen.findByRole('switch', { name: 'Every organization' }));
    await waitFor(() => expect(api.to(USE).at(-1)?.query.get('all')).toBe('true'));
  });

  it('saves what is kept, with errors under the field', async () => {
    const api = mockApi({ [USE]: answer(), [SETTINGS]: { count: true, replay: true, replayDays: 14 } });
    show(<DashAppUse title="DashApp use" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'What is kept of the use of DashApp' }));
    await userEvent.click(dialog.getByRole('switch', { name: /^Keep visits as replays/ }));
    const days = dialog.getByRole('spinbutton', { name: /Days a replay is kept/ });
    await userEvent.clear(days);
    await userEvent.type(days, '120');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Keep replays 1 to 90 days')).toBeInTheDocument();
    await userEvent.clear(days);
    await userEvent.type(days, '14');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await toast('Saved. New visits are kept as replays.');
    expect(api.to(SETTINGS)[0]?.body).toEqual({ count: true, replay: true, replayDays: 14 });
    await waitFor(() => expect(api.to(USE).length).toBeGreaterThan(1));
  });

  it('says only saved when replays stay off, and closes on cancel', async () => {
    mockApi({ [USE]: answer(), [SETTINGS]: { count: true, replay: false, replayDays: 30 } });
    show(<DashAppUse title="DashApp use" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Settings' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Save' }));
    await toast('Saved.');
  });
});
