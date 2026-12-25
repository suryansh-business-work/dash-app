import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import type { PortalDefinition } from '@dashapp/platform-ui';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, owner, pick } from '../../fixtures.ts';
import type { Survey } from '../detail/tabsApi.ts';
import { INVALID, PublicSurvey } from './PublicSurvey.tsx';
import { SurveySettings } from './SurveySettings.tsx';

vi.setConfig({ testTimeout: 30_000 });

const survey: Survey = {
  id: 's1', title: 'Venue fit', description: 'Old', category: 'business', subCategory: 'Cafe', active: true, createdAt: null, updatedAt: null,
  questions: [
    { qid: 'a', type: 'TEXT', label: 'First', help: '', required: false, multi: false, options: [] },
    { qid: 'b', type: 'TEXT', label: 'Second', help: '', required: false, multi: false, options: [] },
    { qid: 'c', type: 'TEXT', label: 'Third', help: '', required: false, multi: false, options: [] },
  ],
  sections: [{ key: 's', title: 'One', questions: [] }, { key: 't', title: 'Two', questions: [] }],
};

const labels = (dialog: HTMLElement) => within(dialog).getAllByLabelText('Question').map((i) => (i as HTMLInputElement).value);

describe('Lead surveys settings, editing', () => {
  it('edits a survey: reorders, removes, adds a section, help text, details and the active switch', async () => {
    const api = mockApi({ [`GET ${CRM}/surveys`]: { surveys: [survey] }, [`PUT ${CRM}/surveys/s1`]: survey, [`PATCH ${CRM}/surveys/s1`]: survey, [`POST ${CRM}/surveys/s1`]: survey });
    renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition });
    expect(await screen.findByText('Business / Cafe · 3 questions in 2 steps')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit survey' });
    expect(labels(dialog)).toEqual(['First', 'Second', 'Third']);
    expect(within(within(dialog).getByRole('group', { name: 'Question 1' })).getByRole('button', { name: 'Move up' })).toBeDisabled();
    await userEvent.click(within(within(dialog).getByRole('group', { name: 'Question 1' })).getByRole('button', { name: 'Move down' }));
    expect(labels(dialog)).toEqual(['Second', 'First', 'Third']);
    await userEvent.click(within(within(dialog).getByRole('group', { name: 'Question 3' })).getByRole('button', { name: 'Move up' }));
    expect(labels(dialog)).toEqual(['Second', 'Third', 'First']);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Remove question 2' }));
    expect(labels(dialog)).toEqual(['Second', 'First']);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add section' }));
    const section = within(dialog).getByRole('group', { name: 'Question 3' });
    expect(within(section).queryByLabelText('Help text (optional)')).not.toBeInTheDocument();
    await userEvent.click(within(section).getByRole('combobox', { name: 'Type' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Dropdown' }));
    expect(within(section).getByLabelText(/^Options/)).toBeInTheDocument();
    await userEvent.click(within(section).getByRole('combobox', { name: 'Type' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Section' }));
    fireEvent.change(within(section).getByLabelText('Section title'), { target: { value: 'Extra' } });
    fireEvent.change(within(within(dialog).getByRole('group', { name: 'Question 1' })).getByLabelText('Help text (optional)'), { target: { value: 'Be brief' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Presentation' }));
    fireEvent.change(within(dialog).getByLabelText('Description (optional)'), { target: { value: 'New words' } });
    fireEvent.change(within(dialog).getByLabelText('Category (optional)'), { target: { value: 'Bar' } });
    await userEvent.click(within(dialog).getByRole('switch', { name: 'Active' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.calls.filter((c) => c.method !== 'GET')).toHaveLength(1));
    const saved = api.calls.find((c) => c.method !== 'GET')!;
    expect(saved.path).toBe(`${CRM}/surveys/s1`);
    expect(saved.body).toMatchObject({
      title: 'Venue fit', description: 'New words', subCategory: 'Bar', active: false,
      questions: [
        { label: 'Second', help: 'Be brief', type: 'TEXT' },
        { label: 'First', type: 'TEXT' },
        { label: 'Extra', type: 'SECTION' },
      ],
    });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('closes the editor without saving', async () => {
    const api = mockApi({ [`GET ${CRM}/surveys`]: { surveys: [] } });
    renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition });
    await screen.findByText('No surveys yet. Create one to use it on leads.');
    await userEvent.click(screen.getByRole('button', { name: 'New survey' }));
    const dialog = await screen.findByRole('dialog', { name: 'New survey' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.calls.every((c) => c.method === 'GET')).toBe(true);
  });

  it('shows unknown and empty lead types, off surveys, and keeps a survey when delete is cancelled or fails', async () => {
    const off: Survey = { ...survey, id: 's2', title: 'Old one', category: 'ghost', subCategory: '', active: false, sections: [survey.sections[0]!] };
    const every: Survey = { ...survey, id: 's3', title: 'For all', category: '', subCategory: '' };
    const api = mockApi({ [`GET ${CRM}/surveys`]: { surveys: [off, every] }, [`DELETE ${CRM}/surveys/s2`]: { status: 500, body: { error: 'Cannot delete now' } } });
    renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition });
    expect(await screen.findByText('ghost · 3 questions in 1 step')).toBeInTheDocument();
    expect(screen.getByText('Every type · 3 questions in 2 steps')).toBeInTheDocument();
    expect(screen.getByText('Off')).toBeInTheDocument();
    await userEvent.click(screen.getAllByRole('button', { name: 'Delete' })[0]!);
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${CRM}/surveys/s2`)).toHaveLength(0);
    await userEvent.click(screen.getAllByRole('button', { name: 'Delete' })[0]!);
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Cannot delete now')).toBeInTheDocument();
    expect(screen.getByText('Old one')).toBeInTheDocument();
  });

  it('starts a new survey, switched off, as a copy of one', async () => {
    const api = mockApi({ [`GET ${CRM}/surveys`]: { surveys: [survey] }, [`POST ${CRM}/surveys`]: { ...survey, id: 's9' } });
    renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Duplicate' }));
    const dialog = await screen.findByRole('dialog', { name: 'New survey' });
    expect(within(dialog).getByRole('textbox', { name: /^Title/ })).toHaveValue(`Copy of ${survey.title}`);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/surveys`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/surveys`)[0]!.body).toMatchObject({ title: `Copy of ${survey.title}`, active: false });
    expect((api.to(`POST ${CRM}/surveys`)[0]!.body as Survey).questions).toHaveLength(survey.questions.length);
  });

  it('offers only "Every type" when the portal has no lead types, and shows a failed load', async () => {
    const bare = { ...definition, modules: definition.modules.map((m) => (m.id === 'leads' ? { ...m, fields: [] } : m)) } as PortalDefinition;
    mockApi({ [`GET ${CRM}/surveys`]: { surveys: [{ ...survey, category: 'business' }] } });
    const { unmount } = renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition: bare });
    expect(await screen.findByText('business / Cafe · 3 questions in 2 steps')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New survey' }));
    const dialog = await screen.findByRole('dialog', { name: 'New survey' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Presentation' }));
    await pick('Lead type', 'Every type', dialog);
    unmount();
    mockApi({ [`GET ${CRM}/surveys`]: { status: 500, body: { error: 'Surveys are down' } } });
    renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition });
    expect(await screen.findByText('Surveys are down')).toBeInTheDocument();
  });
});

const T = '/api/t/tok';
const page = { kind: 'lead-survey', org: { name: 'acme', logo: null }, page: { title: 'Venue fit', description: '', sections: survey.sections, submitted: false } };

describe('Public survey page, more', () => {
  it('says a link already answered when the page comes back submitted', async () => {
    mockApi({ [`GET ${T}`]: { ...page, page: { ...page.page, submitted: true } } });
    render(<PublicSurvey token="tok" />);
    expect(await screen.findByText('This survey has already been submitted. Thank you!')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Venue fit' })).toBeInTheDocument();
    expect(screen.getByText('A')).toBeInTheDocument();
  });

  it('shows the brand on an invalid link that names its organization', async () => {
    mockApi({ [`GET ${T}`]: { status: 410, body: { error: 'Revoked', status: 'revoked', org: { name: 'Acme', logo: null } } } });
    render(<PublicSurvey token="tok" />);
    expect(await screen.findByText(INVALID)).toBeInTheDocument();
    expect(screen.getByText('Acme')).toBeInTheDocument();
  });

  it('ignores answers that come back after the page has closed', async () => {
    const ok = mockApi({ [`GET ${T}`]: page });
    const first = render(<PublicSurvey token="tok" />);
    first.unmount();
    mockApi({ [`GET ${T}`]: { status: 404, body: { error: 'Gone' } } });
    const second = render(<PublicSurvey token="tok" />);
    second.unmount();
    await waitFor(() => expect(ok.calls).toHaveLength(1));
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByRole('main')).not.toBeInTheDocument();
  });
});
