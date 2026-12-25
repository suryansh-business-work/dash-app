import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import { API, definition, member, owner } from '../fixtures.ts';
import { MailRules } from './MailRules.tsx';

const R = `${API}/mail-rules`;
const legal = { company: 'Acme Ltd', address: '', contact: '', privacy: '', website: '' };

it('names the kinds of email and the legal footer', async () => {
  const api = mockApi({ [`GET ${R}`]: { status: 500, body: { error: 'Rules are away' } } });
  renderPage(<MailRules />, { definition, session: owner });
  expect(await screen.findByText('Rules are away')).toBeInTheDocument();
  api.set(`GET ${R}`, { kinds: [], legal });
  await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Add a kind' }));
  await userEvent.click(screen.getByRole('button', { name: 'Save kinds and footer' }));
  expect(await screen.findByText('Give it a name')).toBeInTheDocument();
  await userEvent.type(screen.getByLabelText('Name'), 'Events');
  await userEvent.type(screen.getByLabelText('Postal address'), 'Main road 1');
  api.set(`PUT ${R}`, { kinds: [{ key: 'events', label: 'Events' }], legal: { ...legal, address: 'Main road 1' } });
  await userEvent.click(screen.getByRole('button', { name: 'Save kinds and footer' }));
  expect(await screen.findByText('Kinds and footer saved.')).toBeInTheDocument();
  await waitFor(() => expect(api.to(`PUT ${R}`)[0]?.body).toMatchObject({ kinds: [{ key: '', label: 'Events' }], legal: { company: 'Acme Ltd', address: 'Main road 1' } }));
});

it('is read-only for a member', async () => {
  mockApi({ [`GET ${R}`]: { kinds: [{ key: 'news', label: 'News' }], legal } });
  renderPage(<MailRules />, { definition, session: member });
  expect(await screen.findByLabelText('Company')).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Save kinds and footer' })).toBeNull();
});
