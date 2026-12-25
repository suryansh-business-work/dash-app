import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, pick } from '../../fixtures.ts';
import { SurveysTab } from './SurveysTab.tsx';
import type { Survey, SurveyEntry } from './tabsApi.ts';

vi.setConfig({ testTimeout: 30_000 });

const L = `${CRM}/leads/l1`;
let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => window.removeEventListener('dashapp:notify', onToast));
const toasted = (message: string) => waitFor(() => expect(toasts).toContain(message));

const survey = (over: Partial<Survey>): Survey => ({
  id: 's1', title: 'Venue fit', description: '', category: '', subCategory: '', active: true, createdAt: null, updatedAt: null, questions: [],
  sections: [{ key: 'intro', title: 'Intro', questions: [{ key: 'q1', label: 'Seats', kind: 'text', required: false, options: [], hint: 'Roughly' }] }],
  ...over,
});
const entry = (over: Partial<SurveyEntry>): SurveyEntry => ({
  id: 'e1', lead: 'l1', survey: 's1', surveyTitle: 'Venue fit', source: 'LINK', status: 'pending', link: 'k1', answers: {}, generatedBy: '',
  generatedAt: null, submittedBy: null, submittedAt: null, revokedAt: null, ...over,
});

function clipboard(writeText: () => Promise<void>) {
  Object.defineProperty(navigator, 'clipboard', { value: { writeText: vi.fn(writeText) }, configurable: true });
}

describe('Survey tab', () => {
  it('picks a survey, refuses entries it cannot open and reports failed saves', async () => {
    const api = mockApi({
      [`GET ${L}/surveys`]: {
        surveys: [survey({ category: 'business', subCategory: 'cafe', description: 'About the venue' }), survey({ id: 's2', title: 'Pricing' })],
        suggested: null, leadType: 'business', category: '',
        entries: [
          entry({ submittedAt: '2026-12-11T10:00:00Z' }),
          entry({ id: 'e2', survey: 'gone', surveyTitle: 'Old survey', source: 'MANUAL', status: 'filled', link: null, generatedBy: 'sam@acme.com', generatedAt: '2026-12-01T10:00:00Z' }),
          entry({ id: 'e3', surveyTitle: 'Revoked one', status: 'revoked', source: 'APP' }),
        ],
      },
      [`POST ${L}/surveys`]: { status: 500, body: { error: 'Could not save.' } },
    });
    renderPage(<SurveysTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByRole('combobox', { name: 'Survey' })).toHaveTextContent('Venue fit · business / cafe');
    expect(screen.getByText('App')).toBeInTheDocument();
    expect(screen.getByText('Revoked')).toBeInTheDocument();
    expect(screen.getByText(/ · sam@acme\.com$/)).toBeInTheDocument();

    await userEvent.click(screen.getByText('Old survey'));
    await toasted('This survey is no longer active.');
    await userEvent.click(screen.getByText('Revoked one'));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    await pick('Survey', 'Pricing');
    await userEvent.click(screen.getByRole('button', { name: 'Fill manually' }));
    let dialog = await screen.findByRole('dialog', { name: 'Pricing' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await pick('Survey', 'Venue fit · business / cafe');
    await userEvent.click(screen.getByRole('button', { name: 'Fill manually' }));
    dialog = await screen.findByRole('dialog', { name: 'Venue fit' });
    // Enter in a field submits the drawer's form: nothing is saved that way.
    fireEvent.submit(dialog.querySelector('form')!);
    expect(dialog).toBeInTheDocument();
    expect(within(dialog).getByText('About the venue')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Seats'), { target: { value: '40' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save answers' }));
    expect(await within(dialog).findByText('Could not save.')).toBeInTheDocument();
    expect(api.to(`POST ${L}/surveys`)[0]!.body).toEqual({ survey: 's1', answers: { q1: '40' } });
  });

  it('generates a link without the clipboard, copies it again, revokes and deletes with care', async () => {
    clipboard(() => Promise.reject(new Error('denied')));
    const api = mockApi({
      [`GET ${L}/surveys`]: { surveys: [survey({})], suggested: 's1', leadType: 'business', category: '', entries: [entry({})] },
      [`POST ${L}/surveys/link`]: { entry: entry({ id: 'e9' }), url: 'https://crm.dashapp.cloud/s/tok' },
      [`POST ${CRM}/survey-entries/e1/revoke`]: { status: 409, body: { error: 'Already used.' } },
      [`DELETE ${CRM}/survey-entries/e1`]: { status: 500, body: { error: 'Could not delete.' } },
    });
    renderPage(<SurveysTab leadId="l1" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Generate link' }));
    let dialog = await screen.findByRole('dialog', { name: 'Survey link' });
    await toasted('Link generated.');
    expect(within(dialog).queryByText('Copied to the clipboard.')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Copy link' }));
    await toasted('Copy the link by hand.');
    clipboard(() => Promise.resolve());
    await userEvent.click(within(dialog).getByRole('button', { name: 'Copy link' }));
    expect(await within(dialog).findByText('Copied to the clipboard.')).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Revoke' }));
    dialog = await screen.findByRole('dialog', { name: 'Revoke this link?' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Revoke' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Revoke' }));
    await toasted('Already used.');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    dialog = await screen.findByRole('dialog', { name: 'Delete survey entry?' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${CRM}/survey-entries/e1`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await toasted('Could not delete.');
  });

  it('reports a link that could not be made', async () => {
    mockApi({
      [`GET ${L}/surveys`]: { surveys: [survey({})], suggested: 's1', leadType: 'business', category: '', entries: [] },
      [`POST ${L}/surveys/link`]: { status: 500, body: { error: 'Links are off.' } },
    });
    renderPage(<SurveysTab leadId="l1" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Generate link' }));
    await toasted('Links are off.');
    expect(screen.getByRole('button', { name: 'Generate link' })).toBeEnabled();
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${L}/surveys`]: { status: 500, body: { error: 'Surveys are down.' } } });
    renderPage(<SurveysTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Surveys are down.')).toBeInTheDocument();
  });
});
