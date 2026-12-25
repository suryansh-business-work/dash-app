/** Saying yes or no to who comes, and questions of a kind on the booking form. */
import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { BookingsPage } from '../bookings/BookingsPage.tsx';
import { askRows, eventSchema } from '../events/EventForm.tsx';
import { EventsPage } from '../events/EventsPage.tsx';
import type { Ask } from '../public/page.ts';
import { API, booking, click, dialog, event, open, pick, plan, press, quote, row, type } from './fixtures.tsx';
import { eventFacts, GET, here, mine, POST, prove, visit } from './visit.tsx';

const E = `${API}/events/e1`;
const comer = (change = {}) => ({ ...row({ id: 'b1', status: 'pending' }), email: 'ida@example.com', phone: '', price: 15, people: [], waitTeam: true, ...change });

describe('a request, for the team', () => {
  const asks = event({}, { bookings: [comer(), comer({ id: 'b2', name: 'Olaf', waitTeam: false })], plan: plan({ approval: true }) });

  it('is accepted or declined in the list of the event', async () => {
    const { api } = open(EventsPage, 'events/e1', { [`GET ${E}`]: asks, [`POST ${API}/bookings/b1/confirm`]: booking(), [`POST ${API}/bookings/b1/decline`]: booking() });
    await press('Accept Ida Moe');
    expect(await screen.findByText('Ida Moe is accepted.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Accept Olaf' })).toBeNull();
    click('Decline Ida Moe');
    let ask = await dialog();
    fireEvent.click(ask.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    click('Decline Ida Moe');
    ask = await dialog();
    fireEvent.change(ask.getByLabelText('What the visitor is told'), { target: { value: 'Members only.' } });
    fireEvent.click(ask.getByRole('button', { name: 'Decline' }));
    expect(await screen.findByText('The request is declined.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/bookings/b1/decline`)[0]!.body).toEqual({ note: 'Members only.' });
    await waitFor(() => expect(api.to(`GET ${E}`)).toHaveLength(3));
    click('About', 'tab');
    expect(await screen.findByText('You approve each booking')).toBeInTheDocument();
  });

  it('is declined on the booking', async () => {
    const B = `${API}/bookings/b1`;
    const { api } = open(BookingsPage, 'bookings/b1', { [`GET ${B}`]: booking({ status: 'pending' }, { waitTeam: true }), [`POST ${B}/decline`]: booking({ status: 'cancelled' }) });
    await press('Decline');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Decline' }));
    await waitFor(() => expect(api.to(`POST ${B}/decline`)[0]?.body).toEqual({ note: '' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Accept' })).toBeNull());
  });
});

describe('the questions of an event', () => {
  it('take over the lines of older events', () => {
    const tee = { text: 'Size?', kind: 'choice', options: ['S', 'M'], needed: true };
    expect(askRows({ questions: 'Diet?\n\n Level? * \n', asks: [tee] })).toEqual([
      { text: 'Diet?', kind: 'text', options: '', needed: false }, { text: 'Level?', kind: 'text', options: '', needed: true }, { ...tee, options: 'S\nM' },
    ]);
  });

  it('need two choices to choose from', () => {
    const { errors } = checkForm(eventSchema, { ...plan(), picture: [], every: '', interval: 1, weekdays: [], until: '', asks: [{ text: '', kind: 'choice', options: 'S\n', needed: false }, { text: 'Diet?', kind: 'text', options: '', needed: false }] });
    expect(errors).toEqual({ 'asks.0.text': 'Write the question.', 'asks.0.options': 'Write at least 2 choices, one on each line.' });
  });

  it('are made in the form', async () => {
    const e = event({}, { plan: plan({ questions: 'Diet?*' }) });
    const { api } = open(EventsPage, 'events/e1/edit', { [`GET ${E}`]: e, [`PUT ${E}`]: e });
    const first = within(await screen.findByRole('group', { name: 'Question 1' }));
    expect(first.getByLabelText(/^Question/)).toHaveValue('Diet?');
    click('Add a question');
    const second = within(await screen.findByRole('group', { name: 'Question 2' }));
    fireEvent.change(second.getByLabelText(/^Question/), { target: { value: 'Size?' } });
    fireEvent.mouseDown(second.getByRole('combobox', { name: 'Answer' }));
    fireEvent.click(await screen.findByRole('option', { name: 'One of some choices' }));
    fireEvent.change(await second.findByLabelText(/^Choices/), { target: { value: 'S\nM' } });
    click('You approve each booking', 'switch');
    click('Save changes');
    await waitFor(() => expect(api.to(`PUT ${E}`)[0]?.body).toMatchObject({
      plan: { approval: true, questions: '', asks: [{ text: 'Diet?', kind: 'text', options: [], needed: true }, { text: 'Size?', kind: 'choice', options: ['S', 'M'], needed: false }] },
    }));
  });
});

describe('a request, for the visitor', () => {
  const ask = (question: string, kind: string, needed: boolean, options: string[] = []): Ask => ({ question, kind, needed, options });
  const asks = [ask('Diet?', 'text', false), ask('About you', 'long', true), ask('Size?', 'choice', true, ['S', 'M']), ask('I can swim', 'tick', true), ask('First time', 'tick', false)];
  const routes = { [GET('/events/e1')]: eventFacts({ approval: true, questions: asks, payment: 'before' }), [POST('/book')]: { ...mine(), key: 'key1' }, [GET('/my')]: mine({ waitTeam: true, status: 'pending' }), [POST('/quote')]: quote({ now: 40 }) };

  it('answers each kind of question and is sent for a yes', async () => {
    const { api } = visit('/e/e1', routes);
    expect(await screen.findByText('We look at each request and answer by email.')).toBeInTheDocument();
    await prove();
    await screen.findByLabelText(/^Your name/);
    expect(await screen.findByText('You pay once we have said yes. How to pay comes then.')).toBeInTheDocument();
    type(/^Your name/, 'Ida Moe');
    click('I accept these rules', 'checkbox');
    click('Send the request');
    expect(await screen.findByText('Please answer this.')).toBeInTheDocument();
    type(/^About you/, 'I run.');
    await pick(/^Size\?/, 'M');
    click('Send the request');
    expect(await screen.findByText('Please tick this.')).toBeInTheDocument();
    click('I can swim *', 'checkbox');
    click('Send the request');
    await waitFor(() => expect(here()).toBe('/my#key1'));
    expect(api.to(POST('/book'))[0]!.body).toMatchObject({ answers: ['', 'I run.', 'M', 'true', ''], invites: [] });
    expect(await screen.findByText('We have your request and answer by email.')).toBeInTheDocument();
  });
});
