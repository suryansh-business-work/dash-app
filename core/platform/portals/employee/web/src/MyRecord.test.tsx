import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { definition, meAnswer, member, ME, profile } from './fixtures.ts';
import { MyRecord } from './MyRecord.tsx';

const page = () => renderPage(<MyRecord title="My record" />, { definition, session: member });

describe('My record', () => {
  it('shows the job, contact, salary account and leave balances', async () => {
    const all = { policies: [{ id: 'a', waits: true }, { id: 'b', waits: false, acceptedAt: '2026-11-02T09:00:00.000Z' }, { id: 'c', waits: false }], papers: [{ id: 'd', status: 'sent' }, { id: 'e', status: 'opened' }, { id: 'f', status: 'signed' }] };
    mockApi({ [`GET ${ME}`]: meAnswer(), [`GET ${ME}/policies`]: all });
    page();
    expect(await screen.findByRole('heading', { name: 'Asha Rao' })).toBeInTheDocument();
    expect((await screen.findByText('Policies to accept')).parentElement).toHaveTextContent('Policies to accept1');
    expect(screen.getByText('Papers to sign').parentElement).toHaveTextContent('Papers to sign2');
    expect(screen.getByRole('link', { name: 'Open' })).toHaveAttribute('href', '/o/acme/policies');
    expect(screen.getByText('EMP-0042')).toBeInTheDocument();
    expect(screen.getByText('••••9012')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'Leave balances' })).toHaveTextContent('Casual8');
    expect(screen.getByRole('table', { name: 'Leave balances' })).toHaveTextContent('Unpaid');
  });

  it('says so when HR has not added the record yet', async () => {
    mockApi({ [`GET ${ME}`]: meAnswer({ profile: null, balances: null }) });
    page();
    expect(await screen.findByText('HR has not added your record yet')).toBeInTheDocument();
  });

  it('shows a failed load with a retry', async () => {
    const api = mockApi({ [`GET ${ME}`]: { status: 500, body: { error: 'The server is down.' } } });
    page();
    expect(await screen.findByText('The server is down.')).toBeInTheDocument();
    api.set(`GET ${ME}`, meAnswer());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('heading', { name: 'Asha Rao' })).toBeInTheDocument();
  });

  it('checks and saves the contact details', async () => {
    const api = mockApi({ [`GET ${ME}`]: meAnswer(), [`PUT ${ME}/contact`]: { profile } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    const email = screen.getByLabelText('Personal email');
    await userEvent.clear(email);
    await userEvent.type(email, 'not-an-email');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Enter a valid email address')).toBeInTheDocument();
    expect(api.to(`PUT ${ME}/contact`)).toHaveLength(0);
    await userEvent.clear(email);
    await userEvent.type(email, 'asha@new.in');
    expect(screen.getByText(/^HR has: Ravi 98765 00000/)).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Name'), 'Ravi');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Say who they are to you')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Relation'), 'brother');
    await userEvent.type(screen.getByLabelText('Their phone'), '98765 00000');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByRole('heading', { name: 'Asha Rao' });
    expect(api.to(`PUT ${ME}/contact`)[0]?.body).toEqual({
      phone: '+91 98765 43210', personalEmail: 'asha@new.in', address: '12 MG Road', permanentAddress: '',
      emergencyName: 'Ravi', emergencyRelation: 'brother', emergencyPhone: '98765 00000', version: 1,
    });
  });

  it('is read-only once the employment has ended', async () => {
    mockApi({ [`GET ${ME}`]: meAnswer({ profile: { ...profile, values: { ...profile.values, status: 'exited' } } }) });
    page();
    expect(await screen.findByText('Your employment has ended, so your record is read-only.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Edit' })).toBeDisabled();
  });

  it('falls back for missing or unknown job details and shows no balances without a leave year', async () => {
    const values = { email: 'asha@acme.com', employmentType: 'apprentice', status: 'suspended' };
    mockApi({ [`GET ${ME}`]: meAnswer({ profile: { ...profile, values }, managerName: null, balances: null }) });
    page();
    expect(await screen.findByRole('heading', { name: 'My record' })).toBeInTheDocument();
    expect(screen.getByText('suspended')).toBeInTheDocument();
    expect(screen.getByText('apprentice')).toBeInTheDocument();
    expect(screen.getByText('Leave balances')).toBeInTheDocument();
    expect(screen.getByText('HR has not set up leave types yet.')).toBeInTheDocument();
    expect(screen.queryByText(/^\d+ days$/)).not.toBeInTheDocument();
  });

  it('shows a notice period and no status chip when HR has not set a status', async () => {
    const { status: _status, ...rest } = profile.values;
    mockApi({ [`GET ${ME}`]: meAnswer({ profile: { ...profile, values: rest } }) });
    page();
    expect(await screen.findByText('30 days')).toBeInTheDocument();
    expect(screen.queryByText('Active')).not.toBeInTheDocument();
  });

  it('marks someone on notice, and closes the contact form without saving', async () => {
    const api = mockApi({ [`GET ${ME}`]: meAnswer({ profile: { ...profile, values: { ...profile.values, status: 'on-notice', emergencyName: 'Ravi' } } }) });
    page();
    expect(await screen.findByText('On notice')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    expect(screen.queryByText(/^HR has:/)).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(api.to(`PUT ${ME}/contact`)).toHaveLength(0);
  });
});
