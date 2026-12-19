import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import { Decisions } from './Decisions.tsx';
import { admin, API, definition, fill, member, pick } from './fixtures.ts';

const LIST = `GET ${API}/m/decisions`;
const REVIEW = `POST ${API}/flow-decisions/d1`;
const decision = (over: Record<string, unknown> = {}) => record({
  question: 'Is it urgent?', workflow: 'Lead triage', run: 'r1', step: 'Ask', options: 'yes\nno\nmaybe', choice: 'yes', reason: 'It burns', confidence: 93, madeBy: 'ai',
  verdict: 'pending', person: 'asha@acme.com', ...over,
}, { id: 'd1' });
const page = (...items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 25 });
const show = (session = admin) => renderPage(<Decisions title="AI decisions" />, { session, definition });
const open = async () => userEvent.click(await screen.findByText('Is it urgent?'));

it('shows why AI chose, and takes a verdict with a lesson', async () => {
  const api = mockApi({ [LIST]: page(decision()), [REVIEW]: decision() });
  show();
  await open();
  expect(screen.getByText('It burns')).toBeInTheDocument();
  expect(screen.getByText('yes, no, maybe')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'The run of Lead triage' })).toHaveAttribute('href', '/o/acme/runs/r1');
  await userEvent.click(screen.getByRole('button', { name: 'Was it right?' }));
  expect(screen.queryByRole('combobox', { name: 'Better' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('radio', { name: 'Wrong' }));
  await userEvent.click(screen.getByRole('combobox', { name: 'Better' }));
  expect(screen.queryByRole('option', { name: 'yes' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('option', { name: 'no' }));
  fill('Lesson (optional)', 'Small fires can wait');
  await userEvent.click(screen.getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(api.to(REVIEW)[0].body).toEqual({ right: false, better: 'no', lesson: 'Small fires can wait' });
  await waitFor(() => expect(api.to(LIST).length).toBeGreaterThan(1));
});

it('can change a verdict back, or leave it', async () => {
  const api = mockApi({ [LIST]: page(decision({ verdict: 'wrong', better: 'no', reviewedBy: 'dev@acme.com', madeBy: 'person' })), [REVIEW]: decision() });
  show();
  await open();
  expect(screen.getByText('A person', { selector: 'dd, dd *' })).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Was it right?' }));
  const dialog = () => within(screen.getByRole('dialog', { name: 'Was it right?' }));
  await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Was it right?' })).not.toBeInTheDocument());
  await userEvent.click(await screen.findByRole('button', { name: 'Was it right?' }));
  await pick('Better', 'maybe');
  await userEvent.click(dialog().getByRole('radio', { name: 'Right' }));
  await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(api.to(REVIEW)[0]?.body).toEqual({ right: true, better: '', lesson: '' }));
});

it('is only to read for members', async () => {
  mockApi({ [LIST]: page(decision({ run: null, step: null, options: null, reason: null, confidence: null })) });
  show(member);
  await open();
  expect(screen.getByText('0%')).toBeInTheDocument();
  expect(screen.queryByRole('link')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Was it right?' })).not.toBeInTheDocument();
});

it('reviews one without known choices', async () => {
  mockApi({ [LIST]: page(decision({ options: null })) });
  show();
  await open();
  await userEvent.click(screen.getByRole('button', { name: 'Was it right?' }));
  await userEvent.click(screen.getByRole('radio', { name: 'Wrong' }));
  expect(screen.getByRole('combobox', { name: 'Better' })).toBeInTheDocument();
});
