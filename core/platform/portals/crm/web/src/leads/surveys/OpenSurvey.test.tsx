import { checkForm, mockApi, type ApiCall } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { surveyCodeSchema, surveyEmailSchema, surveyShareSchema } from '../../schemas.ts';
import { deviceOf, sourceOf } from './openApi.ts';
import { PublicSurvey } from './PublicSurvey.tsx';

vi.setConfig({ testTimeout: 30_000 });

const T = '/api/t/tok';
const KEY = 'crm_survey_visit_tok';
const page = (over: object = {}) => ({
  kind: 'open-survey', org: { name: 'Acme', logo: null },
  page: {
    title: 'After the visit', description: 'Two questions', mode: 'anonymous', thanks: '', ...over,
    sections: [{ key: 's', title: 'You', questions: [
      { key: 'q1', label: 'Your name', kind: 'text', required: true, options: [], hint: null },
      { key: 'q2', label: 'The room', kind: 'single', required: false, options: ['1', '2', '3', '4', '5'], hint: '5 is best' },
    ] }],
  },
});
/** Answers each step of the page by its action. */
const steps = (by: Record<string, unknown>) => (call: ApiCall) => by[(call.body as { action: string }).action];
const open = { visit: 'v1', state: 'seen', answers: {} };
const sent = (api: ReturnType<typeof mockApi>, action: string) => api.to(`POST ${T}`).map((c) => c.body as Record<string, unknown>).filter((b) => b.action === action);

beforeEach(() => {
  window.sessionStorage.clear();
  window.history.replaceState(null, '', '/s/tok?source=news');
});

describe('rules', () => {
  it('checks the share, the address and the code, and reads the source and the device', () => {
    expect(checkForm(surveyShareSchema, { mode: 'odd', thanks: 'x'.repeat(1001), maxAnswers: 0 }).errors).toEqual({ mode: 'Pick how people answer.', thanks: 'Keep the thank-you text under 1000 characters', maxAnswers: 'Enter 1 or more.' });
    expect(checkForm(surveyEmailSchema, { email: ' ' }).errors).toEqual({ email: 'Enter your email address.' });
    expect(checkForm(surveyEmailSchema, { email: 'nobody' }).errors).toEqual({ email: 'Enter an email address like name@example.com.' });
    expect(checkForm(surveyCodeSchema, { code: '12 34' }).errors).toEqual({ code: 'Enter the six digits from the email.' });
    expect(checkForm(surveyCodeSchema, { code: ' 123 456' }).errors).toEqual({});
    expect(sourceOf('?utm_source=ads')).toBe('ads');
    expect(sourceOf('')).toBe('');
    expect(deviceOf('iPad', 800)).toBe('tablet');
    expect(deviceOf('Android Mobile', 400)).toBe('phone');
    expect(deviceOf('Android Mobile', 900)).toBe('tablet');
    expect(deviceOf('Windows NT', 1200)).toBe('computer');
  });
});

describe('a survey for everybody', () => {
  it('keeps answers while typing, sends them without a name and can start again', async () => {
    const api = mockApi({ [`GET ${T}`]: page(), [`POST ${T}`]: steps({ open, save: { ok: true }, finish: { state: 'done' } }) });
    render(<PublicSurvey token="tok" />);
    expect(await screen.findByText('We do not ask who you are.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('After the visit');
    expect(sent(api, 'open')).toEqual([{ action: 'open', visit: '', source: 'news', device: 'computer' }]);
    expect(window.sessionStorage.getItem(KEY)).toBe('v1');
    await userEvent.type(screen.getByLabelText(/Your name/), 'Asha');
    await waitFor(() => expect(sent(api, 'save').at(-1)).toEqual({ action: 'save', visit: 'v1', answers: { q1: 'Asha' } }));
    await userEvent.click(screen.getByRole('radio', { name: '5' }));
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    expect(await screen.findByText('Thank you! Your answers were sent.')).toBeInTheDocument();
    expect(sent(api, 'finish')).toEqual([{ action: 'finish', visit: 'v1', answers: { q1: 'Asha', q2: '5' }, email: '' }]);
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'Answer once more' }));
    expect(await screen.findByLabelText(/Your name/)).toHaveValue('');
    expect(sent(api, 'open')).toHaveLength(2);
  });

  it('goes on where a reload left off, and says what it cannot do', async () => {
    window.sessionStorage.setItem(KEY, 'v1');
    const api = mockApi({ [`GET ${T}`]: page(), [`POST ${T}`]: { status: 500, body: { error: 'Too busy' } } });
    render(<PublicSurvey token="tok" />);
    expect(await screen.findByText('Too busy')).toBeInTheDocument();
    api.set(`POST ${T}`, (call: ApiCall) => {
      const { action } = call.body as { action: string };
      if (action === 'open') return { ...open, state: 'started', answers: { q1: 'Asha' } };
      return new Response(JSON.stringify({ error: action === 'save' ? 'Not kept' : 'This survey is closed.' }), { status: 400, headers: { 'content-type': 'application/json' } });
    });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByLabelText(/Your name/)).toHaveValue('Asha');
    expect(sent(api, 'open').at(-1)).toMatchObject({ visit: 'v1' });
    await userEvent.type(screen.getByLabelText(/Your name/), '!');
    await waitFor(() => expect(sent(api, 'save')).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    expect(await screen.findByText('This survey is closed.')).toBeInTheDocument();
    expect(screen.queryByText('Not kept')).not.toBeInTheDocument();
  });

  it('says that the answers were sent before, also in a window that keeps nothing', async () => {
    const real = window.sessionStorage;
    const refuse = () => { throw new Error('no'); };
    Object.defineProperty(window, 'sessionStorage', { value: { getItem: refuse, setItem: refuse }, configurable: true });
    mockApi({ [`GET ${T}`]: page(), [`POST ${T}`]: steps({ open: { ...open, state: 'done' } }) });
    render(<PublicSurvey token="tok" />);
    expect(await screen.findByText('You have already sent your answers. Thank you!')).toBeInTheDocument();
    Object.defineProperty(window, 'sessionStorage', { value: real, configurable: true });
  });

  it.each([['opened', open], ['refused', { status: 500, body: { error: 'x' } }]])('leaves quietly when the page closes before it is %s', async (_, answer) => {
    let go: (v: unknown) => void = () => undefined;
    const answered = new Promise((done) => { go = done; });
    const api = mockApi({ [`GET ${T}`]: page(), [`POST ${T}`]: () => answered });
    const { unmount } = render(<PublicSurvey token="tok" />);
    await waitFor(() => expect(api.to(`POST ${T}`)).toHaveLength(1));
    unmount();
    go(answer);
    await answered;
    await new Promise((done) => { setTimeout(done, 20); });
    expect(window.sessionStorage.getItem(KEY)).toBeNull();
  });
});

describe('a survey that asks for a proven address', () => {
  const verified = page({ mode: 'verified', thanks: 'See you soon' });
  const refused = (error: string) => new Response(JSON.stringify({ error }), { status: 400, headers: { 'content-type': 'application/json' } });
  const start = async (by: object) => {
    const api = mockApi({ [`GET ${T}`]: verified, [`POST ${T}`]: steps({ open: { ...open, state: 'started', answers: { q1: 'Asha' } }, finish: { state: 'waiting', email: 'a@b.co' }, ...by }) });
    render(<PublicSurvey token="tok" />);
    expect(await screen.findByText('At the end we ask for your email address and send a code to it.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Continue' }));
    return api;
  };

  it('asks for the address, then the code, and thanks', async () => {
    const api = await start({ verify: { state: 'done', copied: true }, resend: { state: 'waiting' } });
    await userEvent.click(await screen.findByRole('button', { name: 'Back to your answers' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Continue' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Send the code' }));
    expect(await screen.findByText('Enter your email address.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Email address/), 'A@b.co');
    await userEvent.click(screen.getByRole('button', { name: 'Send the code' }));
    expect(await screen.findByText(/We sent six digits to a@b.co/)).toBeInTheDocument();
    expect(sent(api, 'finish')[0]).toMatchObject({ answers: { q1: 'Asha' }, email: 'A@b.co' });
    await userEvent.click(screen.getByRole('button', { name: 'Use another address' }));
    expect(await screen.findByLabelText(/Email address/)).toHaveValue('A@b.co');
    await userEvent.click(screen.getByRole('button', { name: 'Send the code' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Send a new code' }));
    expect(await screen.findByText('A new code is on its way.')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: /Code/ }), '123 456');
    await userEvent.click(screen.getByRole('button', { name: 'Confirm' }));
    expect(await screen.findByText('See you soon')).toBeInTheDocument();
    expect(sent(api, 'verify')).toEqual([{ action: 'verify', visit: 'v1', code: '123456' }]);
  });

  it('says what went wrong with a code and with the copy', async () => {
    const api = await start({ finish: { state: 'waiting' }, verify: refused('This is not the code we sent.'), resend: refused('Ask for a new code in 40 seconds.') });
    await userEvent.type(await screen.findByLabelText(/Email address/), 'a@b.co');
    await userEvent.click(screen.getByRole('button', { name: 'Send the code' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Send a new code' }));
    expect(await screen.findByText('Ask for a new code in 40 seconds.')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: /Code/ }), '000000');
    await userEvent.click(screen.getByRole('button', { name: 'Confirm' }));
    expect(await screen.findByText('This is not the code we sent.')).toBeInTheDocument();
    api.set(`POST ${T}`, steps({ verify: { state: 'done', copied: false } }));
    await userEvent.click(screen.getByRole('button', { name: 'Confirm' }));
    expect(await screen.findByText(/We could not email your copy/)).toBeInTheDocument();
  });
});
