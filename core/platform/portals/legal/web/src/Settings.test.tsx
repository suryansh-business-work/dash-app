import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { LegalSettings } from './api.ts';
import { definition, LEGAL, member, owner } from './fixtures.ts';
import { Settings } from './Settings.tsx';

const settings: LegalSettings = {
  allowDraw: true, allowType: true, allowUpload: false, expiryDays: 30, reminderDays: 3, renewalDays: 30, alertEmails: ['legal@acme.com'], receipts: true,
  publicPages: false, publicGrievances: false, publicAppeals: false, publicRequests: false, publicReports: false, detailsReasons: ['fraud'],
  blockedWords: [], allowedDomains: [], checkWithAi: false,
};
const KEYS = `${LEGAL}/api-keys`;
const answer = { settings, version: 2, publicUrl: 'https://legal.example.com/p/acme' };
const AT = `${LEGAL}/settings`;
const open = (session = owner) => renderPage(<Settings title="Legal settings" />, { definition, session });

describe('Settings', () => {
  it('saves what an owner changes and shows the public page once something is open', async () => {
    const api = mockApi({ [`GET ${KEYS}`]: { keys: [] }, [`GET ${AT}`]: answer, [`PUT ${AT}`]: { ...answer, version: 3, settings: { ...settings, publicPages: true } } });
    open();
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    expect(await screen.findByLabelText('Draw a signature')).toBeChecked();
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Upload a picture of a signature'));
    await userEvent.click(screen.getByLabelText('Published policies and the grievance officer'));
    expect(screen.queryByLabelText('Something else')).not.toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Fraud or scam'));
    await userEvent.click(screen.getByLabelText('Copyright or trademark'));
    fireEvent.change(screen.getByLabelText('Alert addresses'), { target: { value: 'legal@acme.com\ndesk@acme.com' } });
    fireEvent.change(screen.getByLabelText('Remind every (days)'), { target: { value: '5' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${AT}`)[0]?.body).toEqual({
      settings: { ...settings, allowUpload: true, publicPages: true, detailsReasons: ['copyright'], alertEmails: ['legal@acme.com', 'desk@acme.com'], reminderDays: 5 }, version: 2,
    });
    expect(screen.getByRole('link', { name: answer.publicUrl })).toHaveAttribute('href', answer.publicUrl);
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(api.to(`PUT ${AT}`)[1]?.body).toMatchObject({ version: 3 });
  });

  it('saves the words, sites and AI look that the check of listings uses', async () => {
    const api = mockApi({ [`GET ${KEYS}`]: { keys: [] }, [`GET ${AT}`]: answer, [`PUT ${AT}`]: answer });
    open();
    fireEvent.change(await screen.findByLabelText('Words a listing may not hold'), { target: { value: 'Cash only\n\n  no refunds ' } });
    fireEvent.change(screen.getByLabelText('Sites a listing may link to'), { target: { value: 'shop.example.com' } });
    await userEvent.click(screen.getByLabelText('Let the AI read listings too'));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${AT}`)[0]?.body).toMatchObject({ settings: { blockedWords: ['Cash only', 'no refunds'], allowedDomains: ['shop.example.com'], checkWithAi: true } });
  });

  it('puts an error on its field, and says when nothing was saved', async () => {
    const api = mockApi({
      [`GET ${KEYS}`]: { keys: [] },
      [`GET ${AT}`]: answer,
      [`PUT ${AT}`]: { status: 422, body: { error: 'Check the fields', fields: { allowDraw: 'Allow at least one way to sign', expiryDays: 'Between 1 and 90 days' } } },
    });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Allow at least one way to sign')).toBeInTheDocument();
    expect(screen.getByText('Between 1 and 90 days')).toBeInTheDocument();
    api.set(`PUT ${AT}`, () => { throw new Error('You are offline'); });
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(screen.queryByText('Between 1 and 90 days')).not.toBeInTheDocument();
  });

  it('is only to read for a member', async () => {
    mockApi({ [`GET ${AT}`]: answer });
    open(member);
    expect(await screen.findByText('Only owners and admins can change these.')).toBeInTheDocument();
    expect(screen.getByLabelText('Draw a signature')).toBeDisabled();
    expect(screen.getByLabelText('Alert addresses')).toBeDisabled();
    expect(screen.getByLabelText('Fraud or scam')).toBeDisabled();
    expect(screen.queryByText('Keys for your apps')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save settings' })).not.toBeInTheDocument();
  });

  it('says when it could not load', async () => {
    mockApi({ [`GET ${AT}`]: { status: 500, body: { error: 'Settings are down' } } });
    open();
    expect(await screen.findByText('Settings are down')).toBeInTheDocument();
  });
});
