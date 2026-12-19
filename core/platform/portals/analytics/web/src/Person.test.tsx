import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, eventList, listed, member, profile, show, toast } from './fixtures.ts';
import { Profile } from './Person.tsx';

// jsdom has no canvas for a chart to draw itself again on; its figures are tested through the table beside it.
vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const base = { [`GET ${API}/users/u-1`]: profile, [`GET ${API}/event-list`]: eventList([listed()], { total: 30 }) };

describe('Profile', () => {
  it('tells what is known, and the time by day or month', async () => {
    mockApi(base);
    show(<Profile actor="u-1" onClose={vi.fn()} />);
    expect(await screen.findByText('Email · newsletter')).toBeInTheDocument();
    expect(screen.getByText('1 and 2')).toBeInTheDocument();
    expect(screen.getByText('web, ios')).toBeInTheDocument();
    expect(screen.getByText('Hindi')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Time by' }));
    await userEvent.click(screen.getByRole('option', { name: 'Month' }));
    const card = screen.getByRole('heading', { name: 'Monthly time (minutes)' }).closest<HTMLElement>('.MuiCard-root')!;
    await userEvent.click(within(card).getByRole('button', { name: 'Table' }));
    expect(within(card).getByRole('cell', { name: '15' })).toBeInTheDocument();
  });

  it('pages through the timeline and narrows it by kind', async () => {
    const api = mockApi(base);
    show(<Profile actor="u-1" onClose={vi.fn()} />);
    await userEvent.click(await screen.findByRole('button', { name: 'Older' }));
    const last = () => api.to(`GET ${API}/event-list`).at(-1)!.query;
    await waitFor(() => expect(last().get('page')).toBe('2'));
    expect(last().get('person')).toBe('u-1');
    expect(screen.getByRole('button', { name: 'Older' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Newer' }));
    await waitFor(() => expect(last().get('page')).toBe('1'));
    await userEvent.click(screen.getByRole('button', { name: 'Older' }));
    await userEvent.click(screen.getByRole('combobox', { name: 'Show' }));
    await userEvent.click(screen.getByRole('option', { name: 'Clicks' }));
    await waitFor(() => expect([last().get('kind'), last().get('page')]).toEqual(['clicks', '1']));
  });

  it('deletes a person’s data once the reason is given', async () => {
    const api = mockApi({
      ...base,
      [`GET ${API}/person-data`]: { person: 'u-1', events: 40, sessions: 3, devices: 2, named: true },
      [`POST ${API}/person-data/delete`]: { person: 'u-1', events: 40, sessions: 3 },
    });
    const closed = vi.fn();
    show(<Profile actor="u-1" onClose={closed} />);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete this person’s data' }));
    expect(await screen.findByText('40 events and 3 visits from 2 devices, and their name, email and phone number.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete for good' }));
    expect(screen.getByText('Say why, in 3 to 500 characters')).toBeInTheDocument();
    expect(api.to(`POST ${API}/person-data/delete`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Delete for good' })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Delete this person’s data' }));
    await screen.findByText('40 events and 3 visits from 2 devices, and their name, email and phone number.');
    await userEvent.type(screen.getByRole('textbox', { name: /Reason/ }), 'Asked to be forgotten');
    await userEvent.click(screen.getByRole('button', { name: 'Delete for good' }));
    await toast('The tracking data of u-1 is deleted.');
    expect(api.to(`POST ${API}/person-data/delete`)[0]?.body).toEqual({ person: 'u-1', reason: 'Asked to be forgotten' });
    expect(closed).toHaveBeenCalledOnce();
  });

  it('asks for a reason first when the organization wants one', async () => {
    const api = mockApi({ ...base, [`GET ${API}/users/u-1`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { reason: 'Say why' } } } });
    show(<Profile actor="u-1" onClose={vi.fn()} />);
    const why = await screen.findByRole('textbox', { name: 'Why do you open this person?' });
    api.set(`GET ${API}/users/u-1`, profile);
    await userEvent.type(why, 'Ticket 118');
    await userEvent.click(screen.getByRole('button', { name: 'Open' }));
    expect(await screen.findByText('Email · newsletter')).toBeInTheDocument();
    expect(api.to(`GET ${API}/users/u-1`).at(-1)!.query.get('reason')).toBe('Ticket 118');
    await waitFor(() => expect(api.to(`GET ${API}/event-list`)[0]!.query.get('reason')).toBe('Ticket 118'));
  });

  it('does not let members delete', async () => {
    mockApi(base);
    show(<Profile actor="u-1" onClose={vi.fn()} />, member);
    expect(await screen.findByText('Email · newsletter')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Delete/ })).not.toBeInTheDocument();
  });
});
