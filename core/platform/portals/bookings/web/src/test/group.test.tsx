import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { EventsPage } from '../events/EventsPage.tsx';
import type { TeamGroup } from '../api.ts';
import type { Group } from '../public/page.ts';
import { API, click, event, from, here, open, plan, press, type } from './fixtures.tsx';
import { GET, mine, POST, visit } from './visit.tsx';

const one = { id: 'm1', name: 'Olaf', text: 'Who brings clay?', team: false, at: from(-1), mine: false, reported: false };
const chat = (change: Partial<Group> = {}): Group => ({ messages: [one, { ...one, id: 'm2', name: 'Ida', text: 'I do.', mine: true }, { ...one, id: 'm3', name: 'Acme Studio', text: 'Doors open at six.', team: true }, { ...one, id: 'm4', name: 'Bo', text: 'Buy my car', reported: true }], muted: false, open: true, name: 'Ida', ...change });

describe('the chat on the private page of a booking', () => {
  const show = (answer: unknown) => visit('/my#k1', { [GET('/my')]: mine({ kind: 'event', chat: true }), [GET('/my/group')]: answer, [POST('/my/group')]: chat({ muted: true }) }).api;
  const steps = (api: ReturnType<typeof show>) => api.to(POST('/my/group')).map((c) => c.body);

  it('shows who writes, and sends what is written', async () => {
    const api = show(chat());
    const list = within(await screen.findByRole('list', { name: 'Messages of the group' }));
    for (const who of [/^Olaf,/, /^You,/, /^Acme Studio \(the team\),/, 'Reported']) expect(list.getByText(who)).toBeInTheDocument();
    expect(list.getAllByRole('button')).toHaveLength(1);
    expect(screen.getByText(/They see you as Ida, and nothing else/)).toBeInTheDocument();
    type(/^Message to the group/, 'See you');
    click('Send to the group');
    await waitFor(() => expect(steps(api)).toEqual([{ say: 'See you' }]));
    await waitFor(() => expect(screen.getByLabelText(/^Message to the group/)).toHaveValue(''));
  });

  it('reports a message after a question', async () => {
    const api = show(chat());
    await press('Report the message by Olaf');
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(steps(api)).toEqual([]);
    click('Report the message by Olaf');
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Report' }));
    await waitFor(() => expect(steps(api)).toEqual([{ report: 'm1' }]));
  });

  it('is muted and heard again', async () => {
    const api = show(chat({ messages: [], open: false }));
    expect(await screen.findByText('Nobody has written yet.')).toBeInTheDocument();
    expect(screen.getByText('This chat is closed now.')).toBeInTheDocument();
    const mute = () => fireEvent.click(screen.getByRole('switch', { name: /^Mute/ }));
    mute();
    expect(await screen.findByText('You get no messages about it any more.')).toBeInTheDocument();
    api.set(POST('/my/group'), { status: 500, body: { error: 'Broken.' } });
    mute();
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    api.set(POST('/my/group'), chat());
    mute();
    expect(await screen.findByText('You get the notices of the team again.')).toBeInTheDocument();
    expect(steps(api)).toEqual([{ mute: true }, { mute: false }, { mute: false }]);
  });

  it('looks for new messages while it is open to see, and again after a failure', async () => {
    const every = vi.spyOn(window, 'setInterval');
    const api = show({ status: 500, body: { error: 'Broken.' } });
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    api.set(GET('/my/group'), chat({ messages: [] }));
    click('Try again');
    expect(await screen.findByText('Nobody has written yet.')).toBeInTheDocument();
    const tick = every.mock.calls.find(([, ms]) => ms === 20_000)![0] as () => void;
    every.mockRestore();
    api.set(GET('/my/group'), chat());
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
    act(tick);
    expect(api.to(GET('/my/group'))).toHaveLength(2);
    hidden.mockRestore();
    act(tick);
    expect(await screen.findByText('Who brings clay?')).toBeInTheDocument();
  });
});

describe('the chat for the team', () => {
  const G = `${API}/events/e1/group`;
  const said = { id: 'm1', name: 'Olaf', by: 'visitor', text: 'Buy my car', team: false, at: from(-1), booking: 'b1', reports: 2, removed: '' };
  const group: TeamGroup = { messages: [said, { ...said, id: 'm2', name: 'Acme Studio', by: 'asha@acme.com', team: true, booking: '', reports: 0 }, { ...said, id: 'm3', name: 'Bo', reports: 1, removed: 'asha@acme.com' }] };
  const show = () => open(EventsPage, 'events/e1?tab=group', { [`GET ${API}/events/e1`]: event({}, { plan: plan({ chat: true }) }), [`GET ${G}`]: group, [`POST ${G}`]: { messages: [] }, [`POST ${G}/m1/remove`]: { messages: [] } }).api;

  it('takes a reported message away', async () => {
    const api = show();
    await press('Group chat', 'tab');
    expect(await screen.findByText('Reported 2 times')).toBeInTheDocument();
    expect(screen.getByText(/taken away by asha@acme\.com$/)).toBeInTheDocument();
    click('Take away the message by Olaf');
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${G}/m1/remove`)).toHaveLength(0);
    click('Take away the message by Olaf');
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Take away' }));
    expect(await screen.findByText('Nobody has written yet.')).toBeInTheDocument();
  });

  it('writes a notice, and opens the booking of who wrote', async () => {
    const api = show();
    await press('Group chat', 'tab');
    await screen.findByText('Reported 2 times');
    api.set(`POST ${G}`, group);
    type(/^Notice/, 'Doors open at six.');
    click('Send the notice');
    await waitFor(() => expect(api.to(`POST ${G}`)[0]?.body).toEqual({ text: 'Doors open at six.' }));
    expect(await screen.findByText('The notice is in the chat and on its way.')).toBeInTheDocument();
    click('Open the booking of Olaf');
    expect(here()).toBe('/bookings/b1');
  });
});
