import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { admin, API } from '../fixtures.ts';
import { Answer } from './Answer.tsx';

const REPLY = `POST ${API}/submissions/s1/reply`;
const asked = (values = {}) => record({ name: 'Kiran', email: 'kiran@globex.com', status: 'new', ...values }, { id: 's1', version: 2 });
const open = (values = {}, onSent = vi.fn()) => { renderPage(<Answer submission={asked(values)} onSent={onSent} />, { ...admin, path: '/o/acme' }); return onSent; };

it('sends an answer or a date to the visitor', async () => {
  const api = mockApi({ [REPLY]: {} });
  const onSent = open();
  expect(screen.getByText('Nobody answered this yet.')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Answer or give a date' }));
  const dialog = within(await screen.findByRole('dialog', { name: 'Answer Kiran' }));
  expect(dialog.getByText(/kiran@globex\.com/)).toBeInTheDocument();
  await userEvent.click(dialog.getByRole('button', { name: 'Send' }));
  expect(await dialog.findByText('Write an answer or give a date')).toBeInTheDocument();
  fireEvent.change(dialog.getByLabelText('Time'), { target: { value: '10:30' } });
  await userEvent.click(dialog.getByRole('button', { name: 'Send' }));
  expect(await dialog.findByText('Choose the day of this time')).toBeInTheDocument();
  fireEvent.change(dialog.getByLabelText('Date for the visitor'), { target: { value: '2099-01-04' } });
  await userEvent.click(dialog.getByRole('button', { name: 'Send' }));
  await vi.waitFor(() => expect(onSent).toHaveBeenCalled());
  expect(api.to(REPLY)[0]!.body).toEqual({ text: '', date: '2099-01-04', time: '10:30', version: 2 });
  expect(await screen.findByText('Kiran gets your answer by email.')).toBeInTheDocument();
});

it('shows the answer that was given, and refuses to send over a change', async () => {
  mockApi({ [REPLY]: { status: 409, body: { error: 'Changed' } } });
  open({ answer: 'Yes, gladly.', answerDate: '2099-01-04', answerTime: '10:30', answeredAt: '2026-12-24T10:00:00Z', answeredBy: 'ravi@acme.com' });
  expect(screen.getByText('4 Jan 2099, 10:30')).toBeInTheDocument();
  expect(screen.getByText('Yes, gladly.')).toBeInTheDocument();
  expect(screen.getByText('Sent on 24 Dec 2026 by ravi@acme.com.')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Answer again' }));
  const dialog = within(await screen.findByRole('dialog'));
  await userEvent.click(dialog.getByRole('button', { name: 'Send' }));
  expect(await dialog.findByText(/Someone else changed this message/)).toBeInTheDocument();
  await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
  await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
});

it('does not answer spam', () => {
  mockApi({});
  open({ status: 'spam' });
  expect(screen.queryByRole('button')).not.toBeInTheDocument();
});
