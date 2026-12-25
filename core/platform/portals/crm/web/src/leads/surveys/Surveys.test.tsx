import { checkForm, mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CRM, definition, owner, pick } from '../../fixtures.ts';
import type { Survey, SurveyQuestionDef } from '../detail/tabsApi.ts';
import { INVALID, PublicSurvey, surveyToken } from './PublicSurvey.tsx';
import { surveySchema } from '../../schemas.ts';
import { stepsOf, type TypedQuestion } from './SurveyPreview.tsx';
import { blankQuestion, SurveySettings } from './SurveySettings.tsx';

vi.setConfig({ testTimeout: 30_000 });

const survey: Survey = {
  id: 's1', title: 'Venue fit', description: 'A few questions', category: 'business', subCategory: 'Cafe', active: true, createdAt: null, updatedAt: null,
  questions: [
    { qid: 's', type: 'SECTION', label: 'Space', help: '', required: false, multi: false, options: [] },
    { qid: 'q1', type: 'MCQ', label: 'Seats', help: '', required: true, multi: false, options: ['10', '20'] },
  ],
  sections: [{ key: 's', title: 'Space', questions: [{ key: 'q1', label: 'Seats', kind: 'single', required: true, options: ['10', '20'], hint: null }] }],
};

describe('survey rules', () => {
  it('checks a survey and reads a token', () => {
    const problems = (title: string, ...questions: object[]) => checkForm(surveySchema, { title, questions: questions.map((q) => ({ options: '', ...q })) }).errors;
    expect(problems('')).toEqual({ title: 'Give the survey a title.', questions: 'Add at least one question.' });
    expect(problems('X', { type: 'TEXT', label: ' ' })).toEqual({ 'questions.0.label': 'Give it a label.' });
    expect(problems('X', { type: 'MCQ', label: 'Pick', options: 'a\n\n' })).toEqual({ 'questions.0.options': 'A choice needs at least two options.' });
    expect(problems('X', { type: 'SECTION', label: 'S' })).toEqual({ questions: 'Add at least one question.' });
    expect(problems('X', { ...blankQuestion(), label: 'Name', options: '' })).toEqual({});
    expect(problems('X', { type: 'NUMBER', label: 'Seats', min: '9', max: '3' })).toEqual({ 'questions.0.max': 'The largest is below the smallest.' });
    expect(problems('X', { type: 'RATING', label: 'Stars', max: '12' })).toEqual({ 'questions.0.max': 'Pick 3 to 10.' });
    const after = (thanksButton: string, thanksLink: string) => checkForm(surveySchema, { title: 'X', thanksButton, thanksLink, questions: [{ type: 'TEXT', label: 'Name', options: '' }] }).errors;
    expect(after('Our work', 'https://green.test')).toEqual({});
    expect(after('Our work', '')).toEqual({ thanksLink: 'Give the button its words and its link, or neither.' });
    expect(surveyToken('/s/abc_D-9')).toBe('abc_D-9');
    expect(surveyToken('/s/abc/')).toBe('abc');
    expect(surveyToken('/o/acme/leads')).toBeNull();
  });
});

describe('Lead surveys settings', () => {
  it('shows a survey as people will see it before it is saved', async () => {
    const api = mockApi({ [`GET ${CRM}/surveys`]: { surveys: [] } });
    renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'New survey' }));
    const editor = await screen.findByRole('dialog', { name: 'New survey' });
    await pick('Type', 'Date', within(editor).getByRole('group', { name: 'Question 1' }));
    await userEvent.type(within(editor).getByLabelText('Question'), 'Opening day');
    await userEvent.click(within(editor).getByRole('button', { name: 'Preview' }));
    const preview = await screen.findByRole('dialog', { name: 'Preview' });
    expect(within(preview).getByRole('heading', { name: 'Untitled survey', level: 1 })).toBeInTheDocument();
    await userEvent.type(within(preview).getByLabelText('Opening day'), '2027-03-04');
    await userEvent.click(within(preview).getByRole('button', { name: 'Submit' }));
    expect(await screen.findByText('This is a preview, so nothing was sent.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Preview' })).not.toBeInTheDocument());
    await userEvent.click(within(editor).getByRole('button', { name: 'Preview' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Close the preview' }));
    expect(api.to(`POST ${CRM}/surveys`)).toHaveLength(0);
  });

  it('keeps a cover and the pictures of options', async () => {
    const pictured: Survey = { ...survey, cover: 'https://cdn.test/top.jpg', questions: [{ ...survey.questions[1]!, options: ['10', '20'], pictures: ['', 'https://cdn.test/20.jpg'] }] };
    const api = mockApi({ [`GET ${CRM}/surveys`]: { surveys: [pictured] }, [`PUT ${CRM}/surveys/s1`]: pictured });
    renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    const editor = await screen.findByRole('dialog', { name: 'Edit survey' });
    const options = within(editor).getByLabelText('Options (one per line)');
    expect(options).toHaveValue('10\n20 | https://cdn.test/20.jpg');
    await userEvent.type(options, '{Enter}30 | about{Enter}20');
    await userEvent.click(within(editor).getByRole('button', { name: 'Preview' }));
    const preview = await screen.findByRole('dialog', { name: 'Preview' });
    expect([...preview.querySelectorAll('img')].map((i) => i.getAttribute('src'))).toEqual(['https://cdn.test/top.jpg', 'https://cdn.test/20.jpg']);
    await userEvent.click(within(preview).getByRole('button', { name: 'Close the preview' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Preview' })).not.toBeInTheDocument());
    await userEvent.click(within(editor).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/surveys/s1`)[0]?.body).toMatchObject({
      cover: 'https://cdn.test/top.jpg', questions: [{ options: ['10', '20', '30 | about'], pictures: ['', 'https://cdn.test/20.jpg', ''] }],
    }));
  });

  it('makes the same steps of the questions as the server', () => {
    const q = (type: SurveyQuestionDef['type'], label: string, more: Partial<TypedQuestion> = {}): TypedQuestion => ({ qid: '', type, label, help: '', required: false, multi: false, options: '', ...more });
    const steps = stepsOf('Venue fit', [
      q('TEXT', ''), q('SECTION', 'Empty'), q('SECTION', 'Space'), q('TEXTAREA', 'Tell us', { help: 'In your words' }), q('DATE', 'Day'),
      q('MCQ', 'Seats', { options: '10\n 20 \n\n20', required: true }), q('MCQ', 'Days', { options: 'Sat\nSun', multi: true }), q('RATING', 'Stars'), q('NPS', 'Recommend us?'),
      q('EMAIL', 'Mail', { placeholder: 'you@green.test' }), q('PHONE', 'Phone'), q('NUMBER', 'People', { min: 2, max: 9 }), q('DROPDOWN', 'City', { options: 'Delhi\nPune' }), q('YESNO', 'Parking'), q('RATING', 'Food', { max: 3 }),
    ]);
    expect(steps.map((s) => s.title)).toEqual(['Venue fit', 'Space']);
    expect(steps[0]!.questions[0]).toMatchObject({ label: 'Question 1', kind: 'text' });
    expect(steps[1]!.questions.map((x) => x.kind)).toEqual(['textarea', 'date', 'single', 'multi', 'single', 'single', 'email', 'phone', 'number', 'dropdown', 'single', 'single']);
    expect(steps[1]!.questions[6]!.placeholder).toBe('you@green.test');
    expect(steps[1]!.questions[8]).toMatchObject({ min: 2, max: 9 });
    expect(steps[1]!.questions[10]!.options).toEqual(['Yes', 'No']);
    expect(steps[1]!.questions[11]!.options).toEqual(['1', '2', '3']);
    expect(steps[1]!.questions[0]!.hint).toBe('In your words');
    expect(steps[1]!.questions[2]).toMatchObject({ required: true, options: ['10', '20'] });
    expect(steps[1]!.questions[4]!.options).toEqual(['1', '2', '3', '4', '5']);
    expect(steps[1]!.questions[5]!.options).toHaveLength(11);
  });

  it('lists surveys, creates one with questions and deletes one', async () => {
    const api = mockApi({
      [`GET ${CRM}/surveys`]: { surveys: [survey] },
      [`POST ${CRM}/surveys`]: survey,
      [`DELETE ${CRM}/surveys/s1`]: { ok: true },
    });
    renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition });
    expect(await screen.findByRole('heading', { name: 'Venue fit' })).toBeInTheDocument();
    expect(screen.getByText('Business / Cafe · 1 questions in 1 step')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'New survey' }));
    const dialog = await screen.findByRole('dialog', { name: 'New survey' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Give the survey a title.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/Title/), 'Host fit');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Presentation' }));
    await pick('Lead type', 'Partner', dialog);
    await userEvent.type(within(dialog).getByLabelText('Question'), 'Your name');
    await userEvent.click(within(dialog).getByRole('checkbox', { name: 'Required' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add question' }));
    const second = within(dialog).getByRole('group', { name: 'Question 2' });
    await pick('Type', 'Choice', second);
    await userEvent.type(within(second).getByLabelText('Question'), 'Days');
    await userEvent.type(within(second).getByLabelText('Options (one per line)'), 'Sat{Enter}Sun');
    await userEvent.click(within(second).getByRole('checkbox', { name: 'Several answers' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/surveys`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/surveys`)[0]!.body).toEqual({
      title: 'Host fit', description: '', category: 'partner', subCategory: '', active: true, cover: '', progress: true, thanksTitle: '', thanksButton: '', thanksLink: '',
      questions: [
        { qid: '', type: 'TEXT', label: 'Your name', help: '', required: true, multi: false, options: [], pictures: [], placeholder: '', min: null, max: null },
        { qid: '', type: 'MCQ', label: 'Days', help: '', required: false, multi: true, options: ['Sat', 'Sun'], pictures: ['', ''], placeholder: '', min: null, max: null },
      ],
    });

    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${CRM}/surveys/s1`)).toHaveLength(1));
  });

  it('drags a question to its place, and keeps bounds, the scale and the page after sending', async () => {
    const three: Survey = { ...survey, questions: [{ ...blankQuestion('NUMBER'), qid: 'a', label: 'People' }, { ...blankQuestion('RATING'), qid: 'b', label: 'Food' }] };
    const api = mockApi({ [`GET ${CRM}/surveys`]: { surveys: [three] }, [`PUT ${CRM}/surveys/s1`]: three });
    renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    const editor = await screen.findByRole('dialog', { name: 'Edit survey' });
    const question = (n: number) => within(editor).getByRole('group', { name: `Question ${n}` });
    await userEvent.type(within(question(1)).getByLabelText('Smallest (optional)'), '2');
    await userEvent.type(within(question(1)).getByLabelText('Largest (optional)'), '40');
    await userEvent.type(within(question(1)).getByLabelText('Example in the box (optional)'), '12');
    await pick('Scale', '1 to 10', question(2));
    fireEvent.dragOver(question(1));
    fireEvent.drop(question(1));
    expect(within(question(1)).getByLabelText('Question')).toHaveValue('People');
    const dataTransfer = { setData: vi.fn() };
    fireEvent.dragStart(within(question(2)).getByTitle('Drag to move'), { dataTransfer });
    expect(fireEvent.dragOver(question(1))).toBe(false);
    fireEvent.drop(question(1));
    fireEvent.dragStart(within(question(1)).getByTitle('Drag to move'), { dataTransfer });
    fireEvent.dragEnd(within(question(1)).getByTitle('Drag to move'));
    await userEvent.click(within(editor).getByRole('button', { name: 'Presentation' }));
    await userEvent.click(within(editor).getByRole('button', { name: 'After sending' }));
    await userEvent.type(within(editor).getByLabelText('Thank-you title (optional)'), 'See you');
    await userEvent.type(within(editor).getByLabelText('Button (optional)'), 'Our work');
    await userEvent.type(within(editor).getByLabelText('Link of the button'), 'https://green.test');
    await userEvent.click(within(editor).getByRole('switch', { name: 'Progress bar' }));
    await userEvent.click(within(editor).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/surveys/s1`)[0]?.body).toMatchObject({
      progress: true, thanksTitle: 'See you', thanksButton: 'Our work', thanksLink: 'https://green.test',
      questions: [{ qid: 'b', max: 10 }, { qid: 'a', min: 2, max: 40, placeholder: '12' }],
    }));
  });

  it('says when there are none', async () => {
    mockApi({ [`GET ${CRM}/surveys`]: { surveys: [] } });
    renderPage(<SurveySettings title="Lead surveys" />, { session: owner, definition });
    expect(await screen.findByText('No surveys yet. Create one to use it on leads.')).toBeInTheDocument();
  });
});

const T = '/api/t/tok';

describe('Public survey page', () => {
  it('shows the brand, checks required answers, submits and thanks', async () => {
    const api = mockApi({
      [`GET ${T}`]: { kind: 'lead-survey', org: { name: 'Acme', logo: null }, page: { title: 'Venue fit', description: 'A few questions', sections: survey.sections, submitted: false, progress: true, thanksTitle: 'See you', thanksButton: 'Our work', thanksLink: 'https://green.test' } },
      [`POST ${T}`]: { ok: true },
    });
    render(<PublicSurvey token="tok" />);
    expect(await screen.findByRole('heading', { name: 'Venue fit' })).toBeInTheDocument();
    expect(screen.getByText('Acme')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    expect(await screen.findByText('Please answer Seats')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('radio', { name: '20' }));
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    expect(await screen.findByText('Thank you! Your answers were sent.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'See you' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Our work' })).toHaveAttribute('href', 'https://green.test');
    expect(api.to(`POST ${T}`)[0]!.body).toEqual({ answers: { q1: '20' } });
  });

  it('says an answered link was already submitted, and an unknown one is invalid', async () => {
    mockApi({ [`GET ${T}`]: { status: 410, body: { error: 'This link has already been used.', status: 'used', org: { name: 'Acme', logo: null } } } });
    const { unmount } = render(<PublicSurvey token="tok" />);
    expect(await screen.findByText('This survey has already been submitted. Thank you!')).toBeInTheDocument();
    unmount();
    mockApi({ [`GET ${T}`]: { status: 404, body: { error: 'This link does not exist.' } } });
    render(<PublicSurvey token="tok" />);
    expect(await screen.findByText(INVALID)).toBeInTheDocument();
  });

  it('shows a failed submission', async () => {
    mockApi({
      [`GET ${T}`]: { kind: 'lead-survey', org: { name: 'Acme', logo: '/api/t/tok/logo' }, page: { title: 'Venue fit', description: '', sections: survey.sections, submitted: false } },
      [`POST ${T}`]: { status: 400, body: { error: 'Pick from the options for Seats' } },
    });
    render(<PublicSurvey token="tok" />);
    await userEvent.click(await screen.findByRole('radio', { name: '10' }));
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    expect(await screen.findByText('Pick from the options for Seats')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Acme' })).toHaveAttribute('src', '/api/t/tok/logo');
  });
});
