import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import { API, definition, member } from './fixtures.ts';
import type { MissingDetail } from './foundApi.ts';
import { MissingDetails } from './MissingDetails.tsx';

const M = `${API}/missing-details`;
const phone: MissingDetail = { contact: 'c1', name: 'Asha', field: 'phone', value: '+91 90000 00001', from: 'website' };
const mail: MissingDetail = { contact: 'c2', name: 'Ben', field: 'email', value: 'ben@example.com', from: 'import' };
const press = async (name: string) => userEvent.click(await screen.findByRole('button', { name }));

it('fills in or leaves out what other records tell', async () => {
  const api = mockApi({ [`GET ${M}`]: { total: 2, items: [phone, mail] }, [`POST ${M}/decide`]: { done: 1, failed: [] } });
  renderPage(<MissingDetails />, { definition, session: member });
  expect(await screen.findByRole('heading', { name: 'Missing details found (2)' })).toBeInTheDocument();
  expect(screen.getByText('Phone from a form on your website')).toBeInTheDocument();
  expect(screen.getByText('Email from import')).toBeInTheDocument();
  await press('Use Phone +91 90000 00001 for Asha');
  expect(await screen.findByText('1 detail filled in.')).toBeInTheDocument();
  await press('Leave out Email ben@example.com for Ben');
  expect(await screen.findByText('1 detail left out.')).toBeInTheDocument();
  api.set(`POST ${M}/decide`, { status: 403, body: { error: 'You may not do that' } });
  await press('Use all shown');
  expect(await screen.findByText('You may not do that')).toBeInTheDocument();
  api.set(`POST ${M}/decide`, { done: 1, failed: ['Ben: changed a moment ago.'] });
  api.set(`GET ${M}`, { total: 0, items: [] });
  await press('Use all shown');
  expect(await screen.findByText('1 detail filled in. Ben: changed a moment ago.')).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole('button', { name: 'Use all shown' })).toBeNull());
  const { name: _n, from: _f, ...sent } = phone;
  expect(api.to(`POST ${M}/decide`)[0]?.body).toEqual({ action: 'take', items: [sent] });
  expect(api.to(`POST ${M}/decide`)[1]?.body).toMatchObject({ action: 'leave', items: [{ contact: 'c2' }] });
});
