import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { bookSchema } from '../BookForm.tsx';
import { custom } from '../custom.tsx';
import { API, at, click, find, here, late, open, page, pick, refused, type } from './fixtures.tsx';

const Diary = custom.diary!;

describe('booking', () => {
  const slots = { day: '2026-12-28', times: [{ startsAt: at('10:00'), endsAt: at('10:30'), total: 500, staff: ['Asha'] }, { startsAt: at('10:15'), endsAt: at('10:45'), total: 500, staff: ['Bela'] }] };

  it('needs a client, services and a time', () => {
    const empty = { who: 'known', client: '', name: '', phone: '', email: '', branch: '', services: [{ service: '', staff: '', together: false }], walkIn: false, day: '', startsAt: '', notes: '' };
    expect(checkForm(bookSchema, empty).errors).toEqual({ client: 'Find the client, or add a new one.', branch: 'Choose the branch.', 'services.0.service': 'Choose a service.', day: 'Choose the day.', startsAt: 'Choose a time.' });
    const walkIn = checkForm(bookSchema, { ...empty, who: 'new', walkIn: true, branch: 'b1', services: [{ service: 's1' }] });
    expect(walkIn.errors).toEqual({ name: 'Write the client’s name.', phone: 'A phone number finds them next time.' });
  });

  it('offers the free times and books one', async () => {
    const { api } = open(Diary, 'diary/new?day=2026-12-28&branch=b1', { [`POST ${API}/slots`]: slots, [`POST ${API}/appointments`]: page() });
    expect(screen.getByText(/Choose the branch, the day and the services/)).toBeInTheDocument();
    await find(/^Client/, /Ida Moe/);
    await pick(/^Service/, 'Haircut');
    const ten = await screen.findByRole('button', { name: '10:00' });
    await click('Book');
    expect(await screen.findByText('Choose a time.')).toBeInTheDocument();
    fireEvent.click(ten);
    expect(await screen.findByRole('status')).toHaveTextContent('10:00 to 10:30 with Asha');
    await click('Add a service');
    fireEvent.click(await screen.findByLabelText('At the same time as the service before'));
    const second = screen.getAllByRole('combobox', { name: /^Service/ })[1]!;
    fireEvent.mouseDown(second);
    fireEvent.click(await screen.findByRole('option', { name: 'Facial' }));
    await waitFor(() => expect(api.to(`POST ${API}/slots`)).toHaveLength(2));
    await click('Book');
    await waitFor(() => expect(here()).toBe('/appointments/a1'));
    expect(api.to(`POST ${API}/appointments`)[0]!.body).toEqual({
      client: 'c1', branch: 'b1', walkIn: false, startsAt: at('10:00'), notes: '', services: [{ service: 's1', staff: '', together: false }, { service: 's2', staff: '', together: true }],
    });
  });

  it('says when nothing is free or the question is wrong', async () => {
    let first = true;
    open(Diary, 'diary/new?day=2026-12-28&branch=b1', { [`POST ${API}/slots`]: () => { const now = first; first = false; return now ? { day: '2026-12-28', times: [] } : refused('Nobody chosen here does Facial.', 422); } });
    await pick(/^Service/, 'Haircut');
    expect(await screen.findByText(/Nothing is free on this day/)).toBeInTheDocument();
    await pick(/^Service/, 'Facial');
    expect(await screen.findByText('Nobody chosen here does Facial.')).toBeInTheDocument();
  });

  it('takes a new client who walks in', async () => {
    const { api } = open(Diary, 'diary/new', { [`POST ${API}/appointments`]: page() });
    await click('A new client', 'radio');
    type(/^Name/, 'Ben Roy');
    type(/^Phone(?!.*code)/, '9876543210');
    fireEvent.click(screen.getByLabelText('Walk-in: the client is here now'));
    await pick(/^Branch/, 'Main');
    await pick(/^Service/, 'Haircut');
    await click('Book');
    await waitFor(() => expect(api.to(`POST ${API}/appointments`)[0]!.body).toMatchObject({ walkIn: true, startsAt: '', newClient: { name: 'Ben Roy' } }));
  });

  it('may be left while the free times are looked up', async () => {
    const asked = late(slots);
    const { api, unmount } = open(Diary, 'diary/new?day=2026-12-28&branch=b1', { [`POST ${API}/slots`]: asked.route });
    await pick(/^Service/, 'Haircut');
    await waitFor(() => expect(api.to(`POST ${API}/slots`)).toHaveLength(1));
    unmount();
    asked.come();
    await asked.route();
    expect(screen.queryByRole('button', { name: '10:00' })).not.toBeInTheDocument();
  });
});
