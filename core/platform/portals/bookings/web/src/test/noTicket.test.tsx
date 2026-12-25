import { screen, waitFor } from '@testing-library/react';
import { CheckIn } from '../CheckIn.tsx';
import type { Found } from '../api.ts';
import { API, click, from, open, press, today, type } from './fixtures.tsx';

const found = (change: Partial<Found> = {}): Found => ({ id: 'b1', number: 'BK-1', name: 'Ida Moe', what: 'Yoga', startsAt: from(1), timeZone: 'UTC', of: 3, came: 1, to: ['i…@example.com', 'WhatsApp …678'], ...change });
const FIND = `GET ${API}/check-in/find`;
const CODE = `POST ${API}/check-in/code`;
const ENTER = `POST ${API}/check-in/enter`;
const show = (...bookings: Found[]) => open(CheckIn, 'check-in?event=e1', {
  [`GET ${API}/today`]: today(), [FIND]: { bookings }, [CODE]: { ticket: 't1', to: ['i…@example.com'] },
  [ENTER]: { booking: 'b1', number: 'BK-1', what: 'Yoga', name: 'Ida Moe', came: 3, of: 3, startsAt: from(1), timeZone: 'UTC', unpaid: 0 },
}).api;
const find = (q: string) => { type('Name, email, phone or booking number', q); click('Find'); };

it('lets in who tells the code that was sent', async () => {
  const api = show(found());
  find('i');
  expect(await screen.findByText('Write at least 2 letters.')).toBeInTheDocument();
  find('ida');
  await press('Send a code to Ida Moe');
  expect(Object.fromEntries(api.to(FIND)[0]!.query)).toEqual({ q: 'ida', event: 'e1' });
  expect(await screen.findByText(/^We sent a code to i…@example\.com\. Ask Ida Moe/)).toBeInTheDocument();
  expect(api.to(CODE)[0]!.body).toEqual({ booking: 'b1' });
  type('How many go in', '3');
  type('Code they got', '123456');
  click('Let in');
  expect(await screen.findByText(/whole number from 1 to 2/)).toBeInTheDocument();
  type('How many go in', '2');
  click('Let in');
  await waitFor(() => expect(api.to(ENTER)[0]?.body).toEqual({ ticket: 't1', code: '123456', people: 2, event: 'e1' }));
  expect(await screen.findByText(/3 of 3 are here/)).toBeInTheDocument();
  expect(screen.getByLabelText('Name, email, phone or booking number')).toHaveValue('');
});

it('stays at the code when it is wrong, and starts again for somebody else', async () => {
  const api = show(found({ of: 1, came: 0 }));
  api.set(ENTER, { status: 422, body: { error: 'Check the fields.', fields: { code: 'This code is not right.' } } });
  find('ida');
  await press('Send a code to Ida Moe');
  type(await screen.findByLabelText('Code they got').then(() => 'Code they got'), '000000');
  expect(screen.queryByLabelText('How many go in')).not.toBeInTheDocument();
  click('Let in');
  expect(await screen.findByText('This code is not right.')).toBeInTheDocument();
  click('Somebody else');
  expect(await screen.findByRole('button', { name: 'Find' })).toBeInTheDocument();
});

it('says why no code can be sent', async () => {
  const api = show(found({ came: 3 }), found({ id: 'b2', name: 'Olaf', to: [] }));
  find('moe');
  expect(await screen.findByText(/everybody is here$/)).toBeInTheDocument();
  expect(screen.getByText(/no email or phone$/)).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /^Send a code/ })).not.toBeInTheDocument();
  api.set(FIND, { bookings: [] });
  find('nobody');
  expect(await screen.findByText(/^Nobody was found/)).toBeInTheDocument();
});
