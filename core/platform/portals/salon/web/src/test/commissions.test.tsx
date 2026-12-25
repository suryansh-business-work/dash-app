import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen } from '@testing-library/react';
import { periodSchema } from '../Commissions.tsx';
import { custom } from '../custom.tsx';
import { settingsSchema } from '../Settings.tsx';
import { API, at, click, list, M, open, rec, refused } from './fixtures.tsx';

describe('commission', () => {
  const sheets = { [`GET ${M}/commissions`]: list(rec('z1', { name: 'Asha', from: '2026-12-01', until: '2026-12-28', services: 3, sales: 2000, amount: 270, tips: 60, net: 330, status: 'draft' }), rec('z2', { name: 'Bela', status: 'paid' })) };

  it('is worked out and approved by owners', async () => {
    expect(checkForm(periodSchema, { from: '2026-12-02', until: '2026-12-01' }).errors).toEqual({ until: 'The last day cannot be before the first.' });
    expect(checkForm(periodSchema, { from: '', until: '2026-12-01' }).errors).toEqual({ from: 'Choose the first day.' });
    const skipped = [[], ['Asha']];
    let fail = true;
    open(custom.commissions!, 'commissions', { ...sheets, [`POST ${API}/commissions/run`]: () => ({ items: [], total: 1, skipped: skipped.shift() }), [`POST ${API}/commissions/z1/approve`]: () => { const now = fail; fail = false; return now ? refused('No email.') : rec('z1', {}); } });
    await click('Work out');
    expect(await screen.findByText('Sheets worked out: 1.')).toBeInTheDocument();
    await click('Work out');
    expect(await screen.findByText(/approved already: Asha/)).toBeInTheDocument();
    await click('Approve');
    expect(await screen.findByText('No email.')).toBeInTheDocument();
    await click('Approve');
    expect(await screen.findByText('Approved. Finance pays it.')).toBeInTheDocument();
  });

  it('is only read by members', async () => {
    open(custom.commissions!, 'commissions', sheets, 'member');
    expect(await screen.findByText('Asha')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Work out' })).not.toBeInTheDocument();
  });
});

describe('rules', () => {
  const saved = { slotMinutes: 15, reminderHours: 24, notifyClients: true, savedAt: '', savedBy: '' };

  it('are saved by owners', async () => {
    expect(checkForm(settingsSchema, { slotMinutes: '4', reminderHours: '169', notifyClients: true }).errors).toEqual({ slotMinutes: 'Use 5 to 120.', reminderHours: 'Use 0 to 168.' });
    let fail = true;
    const { api } = open(custom.settings!, 'settings', { [`GET ${API}/settings`]: saved, [`PUT ${API}/settings`]: () => { const now = fail; fail = false; return now ? refused('Try again.') : saved; } });
    fireEvent.change(await screen.findByLabelText(/^Minutes between/), { target: { value: '20' } });
    await click('Save');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    await click('Save');
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/settings`)[1]!.body).toEqual({ slotMinutes: 20, reminderHours: 24, notifyClients: true });
  });

  it('are read by members', async () => {
    open(custom.settings!, 'settings', { [`GET ${API}/settings`]: { ...saved, savedAt: at('09:00'), savedBy: 'asha@acme.com' } }, 'member');
    expect(await screen.findByText(/^Last saved .* by asha@acme.com\.$/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
  });
});
