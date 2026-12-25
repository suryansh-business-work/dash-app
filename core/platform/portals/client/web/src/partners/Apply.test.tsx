import { jsonResponse, mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { Apply } from './Apply.tsx';
import { call, keepKey, PIECE, readKey, sendFile, type ApplyPage, type Case, type Question } from './api.ts';
import { pageOf } from './page.ts';

const q = (key: string, type: string, more: Partial<Question> = {}): Question => ({ key, label: key, type, required: false, options: [], help: '', ...more });
const page: ApplyPage = {
  org: 'Acme', logo: '/logo.png', open: true, word: 'Supplier', title: 'Supply Acme', intro: 'Hello', maxMb: 1, maxFiles: 2,
  kinds: [{ value: 'supplier', label: 'Supplier' }, { value: 'agency', label: 'Agency' }], filesHint: 'Your brochure', consent: 'Keep my details',
  questions: [q('years', 'number', { required: true, help: 'A number' }), q('site', 'url'), q('since', 'date'), q('about', 'longtext'), q('size', 'select', { options: ['Small', 'Big'] }), q('town', 'text')],
};
const sent: Case = {
  id: 'c1', version: 1, createdAt: '2026-12-01T10:00:00Z', updatedAt: '2026-12-01T10:00:00Z', number: 'P-0001', kind: 'application', title: 'Rao', status: 'waiting',
  about: 'supplier', name: 'Gita Rao', company: '', answers: [{ label: 'Years', value: '4' }], files: [{ id: 'f1', name: 'a.pdf', mime: 'application/pdf', size: 3 }],
  thread: [{ from: 'team', by: '', text: 'How many people?', at: '2026-12-02T10:00:00Z' }, { from: 'them', by: 'gita@rao.test', text: 'Soon', at: '2026-12-02T11:00:00Z' }],
};
const mine = (one: Case | null, more = {}) => ({ email: 'gita@rao.test', case: one, blocked: one ? 'Your application is here already.' : null, signIn: false, draft: null, draftDays: 30, signed: [], phone: null, ...more });
const at = '/api/apply/acme';
const pdf = (name = 'a.pdf', bytes = 'abc') => new File([bytes], name, { type: 'application/pdf' });

beforeEach(() => sessionStorage.clear());

describe('the application page', () => {
  it('proves the address with a code, and goes back for another one', async () => {
    const wrong = 'This is not the code we sent.';
    const api = mockApi({
      [`GET ${at}`]: page, [`POST ${at}/code`]: { ticket: 't1', minutes: 15 }, [`GET ${at}/mine`]: mine(null),
      [`POST ${at}/key`]: { status: 422, body: { error: 'Check the fields.', fields: { code: wrong } } },
    });
    render(<Apply org="acme" />);
    expect(await screen.findByRole('heading', { name: 'Supply Acme' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send me a code' }));
    expect(await screen.findByText(/Enter an email address/)).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Your email/), 'nope{Enter}');
    expect(api.to(`POST ${at}/code`)).toHaveLength(0);
    await userEvent.type(screen.getByLabelText(/Your email/), '@x.test{Enter}');
    expect(await screen.findByText(/We sent a code to nope@x.test. It works for 15 minutes/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Use another address' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Send me a code' }));
    await userEvent.type(await screen.findByLabelText(/Code/), '123 456{Enter}');
    expect(await screen.findByText(wrong)).toBeInTheDocument();
    api.set(`POST ${at}/key`, { key: 'k1' });
    await userEvent.click(screen.getByRole('button', { name: 'Go on' }));
    expect(await screen.findByRole('form', { name: 'Your application' })).toBeInTheDocument();
    expect(api.to(`POST ${at}/key`).at(-1)!.body).toEqual({ ticket: 't1', code: '123456' });
    expect(readKey('acme')).toBe('k1');
    await userEvent.click(screen.getByRole('button', { name: 'Use another address' }));
    expect(await screen.findByLabelText(/Your email/)).toBeInTheDocument();
    expect(readKey('acme')).toBeNull();
  });

  it('checks the form, sends the files and then the application once', async () => {
    keepKey('acme', 'k1');
    const api = mockApi({ [`GET ${at}`]: page, [`GET ${at}/mine`]: mine(null), [`POST ${at}/mine`]: sent, [`POST ${at}/files`]: { status: 422, body: { error: 'This type of file is not allowed.' } } });
    render(<Apply org="acme" />);
    const form = await screen.findByRole('form', { name: 'Your application' });
    await userEvent.click(within(form).getByRole('button', { name: 'Send my application' }));
    for (const m of ['Choose what you apply for.', 'Enter your name.', 'Answer this question.', 'Tick this to go on.']) expect(await within(form).findByText(m)).toBeInTheDocument();
    await userEvent.type(within(form).getByLabelText(/years/), 'four');
    expect(await within(form).findByText('Enter a number.')).toBeInTheDocument();
    await userEvent.type(within(form).getByLabelText(/site/), 'acme.test');
    await userEvent.tab();
    expect(await within(form).findByText('Enter an address that starts with https://.')).toBeInTheDocument();
    await userEvent.clear(within(form).getByLabelText(/site/));
    await userEvent.clear(within(form).getByLabelText(/years/));
    await userEvent.type(within(form).getByLabelText(/years/), '4');
    await userEvent.type(within(form).getByLabelText(/Your name/), 'Gita Rao');
    await userEvent.click(within(form).getByLabelText(/I apply as/));
    await userEvent.click(await screen.findByRole('option', { name: 'Agency' }));
    await userEvent.click(within(form).getByLabelText('Keep my details'));
    const files = within(form).getByLabelText('Add files');
    await userEvent.upload(files, [pdf(), pdf(), pdf()]);
    expect(await within(form).findByRole('alert')).toHaveTextContent('Add at most 2 files.');
    await userEvent.upload(files, pdf('big.pdf', 'x'.repeat(1024 * 1024 + 1)));
    expect(await within(form).findByRole('alert')).toHaveTextContent('at most 1 MB');
    await userEvent.upload(files, pdf());
    expect(await within(form).findByText('This type of file is not allowed.')).toBeInTheDocument();
    api.set(`POST ${at}/files`, { id: 'f1', name: 'a.pdf', mime: 'application/pdf', size: 3 });
    await userEvent.upload(files, pdf());
    await userEvent.click(await within(form).findByRole('button', { name: 'Remove a.pdf' }));
    expect(within(form).queryByRole('button', { name: 'Remove a.pdf' })).toBeNull();
    await userEvent.upload(files, pdf());
    await within(form).findByRole('button', { name: 'Remove a.pdf' });
    api.set(`GET ${at}/mine`, mine(sent));
    await userEvent.click(within(form).getByRole('button', { name: 'Send my application' }));
    expect(await screen.findByRole('heading', { name: 'Your application P-0001' })).toBeInTheDocument();
    expect(api.to(`POST ${at}/mine`).map((c) => c.body)).toEqual([{
      kind: 'agency', name: 'Gita Rao', company: '', phone: '', answers: { years: '4', site: '', since: '', about: '', size: '', town: '' }, files: ['f1'], consent: true,
    }]);
  });

  it('keeps an unfinished form, gives it back and deletes it', async () => {
    keepKey('acme', 'k1');
    const [put, del] = [`PUT ${at}/mine/draft`, `DELETE ${at}/mine/draft`];
    const api = mockApi({ [`GET ${at}`]: page, [`GET ${at}/mine`]: mine(null), [put]: { status: 422, body: { error: 'Use at most 120 characters.' } }, [del]: { status: 429, body: { error: 'Wait a minute.' } } });
    const first = render(<Apply org="acme" />);
    const form = await screen.findByRole('form', { name: 'Your application' });
    await userEvent.type(within(form).getByLabelText(/Your name/), 'Gita');
    await userEvent.type(within(form).getByLabelText(/years/), 'many');
    const later = () => userEvent.click(screen.getByRole('button', { name: 'Save and go on later' }));
    await later();
    expect(await screen.findByText('Use at most 120 characters.')).toBeInTheDocument();
    api.set(put, { days: 30 });
    await later();
    expect(await screen.findByText(/Come back with gita@rao.test within 30 days/)).toBeInTheDocument();
    expect(api.to(put)[1]!.body).toEqual({ kind: '', name: 'Gita', company: '', phone: '', answers: { years: 'many', site: '', since: '', about: '', size: '', town: '' }, files: [] });
    first.unmount();
    const draft = { kind: 'agency', name: 'Gita', company: '', phone: '', answers: { years: 'many' }, files: sent.files, savedAt: '2026-12-01T10:00:00Z' };
    api.set(`GET ${at}/mine`, mine(null, { draft }));
    render(<Apply org="acme" />);
    expect(await screen.findByText(/This is what you saved on/)).toBeInTheDocument();
    expect(screen.getByLabelText(/Your name/)).toHaveValue('Gita');
    expect(screen.getByLabelText(/years/)).toHaveValue('many');
    expect(screen.getByRole('button', { name: 'Remove a.pdf' })).toBeInTheDocument();
    await later();
    await waitFor(() => expect(api.to(put)).toHaveLength(3));
    expect(api.to(put)[2]!.body).toMatchObject({ kind: 'agency', files: ['f1'] });
    const remove = () => userEvent.click(screen.getByRole('button', { name: 'Delete it' }));
    const yes = async () => userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete it' }));
    const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await remove();
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await closed();
    await remove();
    await yes();
    expect(await screen.findByText('Wait a minute.')).toBeInTheDocument();
    await closed();
    api.set(del, {});
    api.set(`GET ${at}/mine`, mine(null));
    await remove();
    await yes();
    await waitFor(() => expect(screen.getByLabelText(/Your name/)).toHaveValue(''));
  });

  it('shows the conversation, answers a question and takes it back', async () => {
    keepKey('acme', 'k1');
    const back = `POST ${at}/mine/withdraw`;
    const api = mockApi({ [`GET ${at}`]: { ...page, logo: null, open: false, intro: undefined }, [`GET ${at}/mine`]: mine(sent), [`POST ${at}/mine/reply`]: sent, [`POST ${at}/files`]: { id: 'f2', name: 'b.pdf', mime: 'application/pdf', size: 3 }, [back]: { status: 422, body: { error: 'This is decided.' } } });
    render(<Apply org="acme" />);
    expect(await screen.findByText('How many people?')).toBeInTheDocument();
    expect(screen.getByText(/Applications are closed at the moment/)).toBeInTheDocument();
    expect(screen.getByText('Waiting for your answer')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Your message/), 'Twelve');
    await userEvent.upload(screen.getByLabelText('Add files'), pdf('b.pdf'));
    await screen.findByRole('button', { name: 'Remove b.pdf' });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(api.to(`POST ${at}/mine/reply`)[0]?.body).toEqual({ text: 'Twelve', files: ['f2'] }));
    await waitFor(() => expect(screen.getByLabelText(/Your message/)).toHaveValue(''));
    await userEvent.click(screen.getByRole('button', { name: 'Take the application back' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(api.to(back)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Take the application back' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Take it back' }));
    expect(await screen.findByText('This is decided.')).toBeInTheDocument();
  });

  it('says what was decided, and opens the form again when the time has come', async () => {
    keepKey('acme', 'k1');
    const small = { ...page, kinds: [page.kinds![0]], questions: [], filesHint: '', consent: '' };
    const no = { ...sent, status: 'declined', thread: [], answers: null };
    const api = mockApi({ [`GET ${at}`]: small, [`GET ${at}/mine`]: mine(no, { blocked: 'You can apply again from 1 Jan 2027.' }) });
    const first = render(<Apply org="acme" />);
    expect(await screen.findByText('You can apply again from 1 Jan 2027.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Apply again' })).toBeNull();
    first.unmount();
    api.set(`GET ${at}/mine`, mine(no, { blocked: null }));
    const second = render(<Apply org="acme" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Apply again' }));
    expect(screen.getByLabelText(/You may keep what I send/)).toBeInTheDocument();
    expect(screen.queryByLabelText(/I apply as/)).toBeNull();
    second.unmount();
    api.set(`GET ${at}/mine`, mine({ ...sent, status: 'approved' }, { signIn: true }));
    const third = render(<Apply org="acme" />);
    expect(await screen.findByRole('link', { name: 'Open my side' })).toHaveAttribute('href', '/partner');
    third.unmount();
    api.set(`GET ${at}/mine`, mine({ ...sent, status: 'approved' }));
    render(<Apply org="acme" />);
    expect(await screen.findByText(/We will write to you about the next steps/)).toBeInTheDocument();
  });

  it('has every agreement read to its end and signed, and shows a new wording again', async () => {
    keepKey('acme', 'k1');
    const agreement = (title: string, hash: string, version = '') => ({ title, text: `The text of ${title}`, version, hash });
    const small = { ...page, kinds: [], questions: [], agreements: [agreement('Terms', 'h1', '2'), agreement('Safety', 'h2')] };
    const post = `POST ${at}/mine`;
    const api = mockApi({ [`GET ${at}`]: small, [`GET ${at}/mine`]: mine(null), [post]: { status: 422, body: { error: 'Check the fields.', fields: { 'agreement.hashes': 'The agreement has changed.' } } } });
    render(<Apply org="acme" />);
    const form = await screen.findByRole('form', { name: 'Your application' });
    const send = () => userEvent.click(within(form).getByRole('button', { name: 'Send my application' }));
    await userEvent.type(within(form).getByLabelText(/Your name/), 'Gita');
    await userEvent.click(within(form).getByLabelText('Keep my details'));
    await send();
    expect(await within(form).findByText('Read it to the end first.')).toBeInTheDocument();
    expect(within(form).getByText('Type your full name to sign.')).toBeInTheDocument();
    const terms = within(form).getByRole('region', { name: 'Terms' });
    const height = (h: number) => Object.defineProperty(terms, 'scrollHeight', { configurable: true, value: h });
    height(900);
    fireEvent.scroll(terms);
    expect(within(form).queryByText('Read to the end.')).toBeNull();
    height(0);
    fireEvent.scroll(terms);
    expect(await within(form).findByText('Read to the end.')).toBeInTheDocument();
    fireEvent.scroll(terms);
    await userEvent.click(within(form).getByRole('button', { name: 'I have read it to the end' }));
    expect(within(form).getByRole('region', { name: 'Safety' })).toHaveFocus();
    await userEvent.type(within(form).getByLabelText(/as your signature/), 'Gita Rao');
    api.set(`GET ${at}`, { ...small, agreements: [agreement('Terms', 'h3', '3')] });
    await send();
    expect(await within(form).findByText('Terms (3)')).toBeInTheDocument();
    expect(within(form).getByText('The agreement has changed.')).toBeInTheDocument();
    expect(api.to(post)[0]!.body).toMatchObject({ agreement: { name: 'Gita Rao', hashes: ['h1', 'h2'] } });
    await userEvent.click(within(form).getByRole('button', { name: 'I have read it to the end' }));
    api.set(post, { status: 429, body: { error: 'Wait a minute.' } });
    await send();
    expect(await screen.findByText('Wait a minute.')).toBeInTheDocument();
    api.set(post, sent);
    api.set(`GET ${at}/mine`, mine(sent, { signed: [{ ...agreement('Terms', 'h3', '3'), name: 'Gita Rao', at: sent.createdAt }] }));
    await send();
    expect(await screen.findByText('Read what you signed: Terms')).toBeInTheDocument();
    expect(api.to(post)[1]!.body).toMatchObject({ agreement: { name: 'Gita Rao', hashes: ['h3'] } });
  });

  it('starts again when the key ended, and tries again after a failure', async () => {
    keepKey('acme', 'old');
    const api = mockApi({ [`GET ${at}`]: { ...page, kinds: undefined, questions: undefined }, [`GET ${at}/mine`]: { status: 403, body: { error: 'Confirm your email address first.' } } });
    const first = render(<Apply org="acme" />);
    expect(await screen.findByLabelText(/Your email/)).toBeInTheDocument();
    first.unmount();
    keepKey('acme', 'k1');
    api.set(`GET ${at}/mine`, () => new Response('<html>', { status: 502 }));
    render(<Apply org="acme" />);
    expect(await screen.findByText('Something went wrong. Please try again.')).toBeInTheDocument();
    api.set(`GET ${at}/mine`, mine(null));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('form', { name: 'Your application' })).toBeInTheDocument();
  });

  it('says when there is no page', async () => {
    const api = mockApi({});
    const first = render(<Apply org="acme" />);
    expect(await screen.findByText('There is no page at this address.')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${at}`, { status: 500, body: null });
    render(<Apply org="acme" />);
    expect(await screen.findByText(/could not be opened/)).toBeInTheDocument();
  });

  it('cuts a file into pieces and names the pages', async () => {
    const asked: Array<[string, number | undefined, string | undefined]> = [];
    vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit) => {
      asked.push([url, (init.body as Blob | undefined)?.size, (init.headers as Record<string, string>)['x-apply-key']]);
      return jsonResponse(asked.length === 1 ? { upload: 'u1', next: PIECE } : { id: 'f1', name: 'a.pdf', mime: 'application/pdf', size: PIECE + 5 });
    }));
    expect(await sendFile('/files', pdf('a.pdf', 'x'.repeat(PIECE + 5)), 'k1')).toMatchObject({ id: 'f1' });
    expect(await call('/x')).toBeDefined();
    expect(asked).toEqual([[`/files?name=a.pdf&size=${PIECE + 5}`, PIECE, 'k1'], [`/files?upload=u1&at=${PIECE}`, 5, 'k1'], ['/x', undefined, undefined]]);
    expect(pageOf('/apply/acme/')).toEqual({ apply: 'acme' });
    expect(['/partner', '/partner/acme/p1', '/partners', '/apply', '/o/acme'].map(pageOf)).toEqual(['partner', 'partner', null, null, null]);
  });
});
