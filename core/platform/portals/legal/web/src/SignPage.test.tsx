import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { PublicPaper } from './publicKit.tsx';
import { SignPage } from './SignPage.tsx';
import { fakeCanvas } from './testkit.tsx';

const paper: PublicPaper = {
  kind: 'contracts', title: 'Office lease', number: 'CTR-000001', facts: [['With', 'Landlord LLP'], ['From', '']], content: '<p>Rent is due monthly.</p>',
  file: { name: 'lease.pdf', size: 900 }, fingerprint: 'abc', signatures: [{ name: 'Lan Lord', designation: 'Owner', signedAt: '2026-11-02T10:00:00Z' }, { name: 'Asha', designation: '', signedAt: null }], signedAt: null,
};
const asked = {
  paper, name: 'Asha Rao', email: 'asha@x.com', designation: 'Director', message: 'Please sign today', from: 'boss@acme.com',
  status: 'opened', closedAt: null, expiresAt: '2026-12-30T18:29:59Z', methods: ['type', 'upload'],
};
const org = { name: 'Acme Corp', logo: 'https://files.example.com/logo.png' };
const sign = (page: object = {}) => ({ kind: 'sign', org, page: { ...asked, ...page } });
const policy = { paper: { ...paper, kind: 'policies', title: 'Privacy Policy', file: null, facts: [], number: '', signatures: [] }, message: '' };
const ANSWER = 'POST /api/signing/tok';
const PAGE = 'GET /api/t/tok';
const open = () => renderPage(<SignPage token="tok" />);

describe('Signing from an emailed link', () => {
  beforeEach(() => vi.restoreAllMocks());

  it('shows what is signed, by whom, and signs it with a typed signature', async () => {
    fakeCanvas();
    const api = mockApi({ [PAGE]: sign(), [ANSWER]: { status: 'signed', closedAt: '2026-12-19T10:00:00Z' } });
    open();
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: 'Office lease' })).toBeInTheDocument();
    expect(screen.getByText('Acme Corp')).toBeInTheDocument();
    expect(screen.getByText(/boss@acme.com asks you to read and sign this contract by/)).toBeInTheDocument();
    expect(screen.getByText('Please sign today')).toBeInTheDocument();
    expect(screen.getByText('Landlord LLP')).toBeInTheDocument();
    expect(screen.getByText('Rent is due monthly.')).toBeInTheDocument();
    expect(screen.getByText(/Lan Lord, Owner, /)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the file: lease.pdf' })).toHaveAttribute('href', '/api/signing/tok/file');
    expect(screen.getByRole('link', { name: 'Download PDF' })).toHaveAttribute('href', '/api/signing/tok/pdf');
    // Nothing is sent until a signature is there.
    await userEvent.click(screen.getByRole('button', { name: 'Sign' }));
    expect(await screen.findByText('A signature is required')).toBeInTheDocument();
    expect(api.to(ANSWER)).toHaveLength(0);
    fireEvent.change(screen.getByLabelText('Type your signature'), { target: { value: 'Asha Rao' } });
    fireEvent.change(screen.getByLabelText('Full name'), { target: { value: '' } });
    await userEvent.click(screen.getByRole('button', { name: 'Sign' }));
    expect(await screen.findByText('Full name is required')).toBeInTheDocument();
    expect(screen.queryByText('A signature is required')).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Full name'), { target: { value: 'Asha Rao' } });
    await userEvent.click(screen.getByRole('button', { name: 'Sign' }));
    expect(await screen.findByText('Tick the box to sign')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('I have read this and I agree to sign it electronically.'));
    await userEvent.click(screen.getByRole('button', { name: 'Sign' }));
    expect(await screen.findByText(/You signed this contract on .* A confirmation is on its way to asha@x.com\./)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Sign' })).not.toBeInTheDocument();
    expect(api.to(ANSWER)[0]?.body).toEqual({
      action: 'sign', fingerprint: 'abc', fullName: 'Asha Rao', designation: 'Director', initials: 'AR', method: 'type', agree: true, image: `data:image/jpeg;base64,${btoa('jpg')}`,
    });
  });

  it('says when the browser cannot make the signature', async () => {
    fakeCanvas(null);
    mockApi({ [PAGE]: sign() });
    open();
    fireEvent.change(await screen.findByLabelText('Type your signature'), { target: { value: 'Asha' } });
    await userEvent.click(screen.getByLabelText('I have read this and I agree to sign it electronically.'));
    await userEvent.click(screen.getByRole('button', { name: 'Sign' }));
    expect(await screen.findByText('Your browser could not make the signature image. Try another browser.')).toBeInTheDocument();
  });

  it('accepts a policy with a full name, and reads it again when its wording changed', async () => {
    const api = mockApi({ [PAGE]: sign(policy) });
    const print = vi.spyOn(window, 'print').mockImplementation(() => {});
    open();
    const name = await screen.findByLabelText('Your full name');
    expect(screen.queryByRole('region', { name: 'Signed by' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Open the file/ })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Print' }));
    expect(print).toHaveBeenCalledOnce();
    fireEvent.change(name, { target: { value: '' } });
    await userEvent.click(screen.getByRole('button', { name: 'Accept' }));
    expect(await screen.findByText('Type your full name')).toBeInTheDocument();
    fireEvent.change(name, { target: { value: 'Asha Rao' } });
    api.set(ANSWER, { status: 409, body: { error: 'The wording changed since you opened it. Read it again first.' } });
    api.set(PAGE, sign({ ...policy, paper: { ...policy.paper, content: '<p>New wording.</p>', fingerprint: 'def' } }));
    await userEvent.click(screen.getByLabelText('I have read this policy and I accept it.'));
    await userEvent.click(screen.getByRole('button', { name: 'Accept' }));
    expect(await screen.findByText('New wording.')).toBeInTheDocument();
    expect(screen.getByText('The wording changed since you opened it. Read it again first.')).toBeInTheDocument();
    api.set(ANSWER, { status: 'signed', closedAt: null });
    await userEvent.click(screen.getByRole('button', { name: 'Accept' }));
    expect(await screen.findByText('You accepted this policy. A confirmation is on its way to asha@x.com.')).toBeInTheDocument();
    expect(api.to(ANSWER)[1]?.body).toEqual({ action: 'sign', fullName: 'Asha Rao', agree: true, fingerprint: 'def' });
  });

  it('lets a person say no and why', async () => {
    const api = mockApi({ [PAGE]: sign(), [ANSWER]: { status: 'declined', closedAt: '2026-12-19T10:00:00Z' } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'I do not agree' }));
    expect(screen.getByText('boss@acme.com gets to read this.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Go back' }));
    expect(screen.getByRole('button', { name: 'Sign' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'I do not agree' }));
    await userEvent.click(screen.getByRole('button', { name: 'Send my answer' }));
    expect(await screen.findByText('Say why, in at most 1000 characters')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Why?'), { target: { value: 'Wrong dates' } });
    api.set(ANSWER, { status: 500, body: { error: 'Try again in a moment' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send my answer' }));
    expect(await screen.findByText('Try again in a moment')).toBeInTheDocument();
    api.set(ANSWER, { status: 'declined', closedAt: '2026-12-19T10:00:00Z' });
    await userEvent.click(screen.getByRole('button', { name: 'Send my answer' }));
    expect(await screen.findByText(/You said no to this contract on /)).toBeInTheDocument();
    expect(api.to(ANSWER)[1]?.body).toMatchObject({ action: 'decline', reason: 'Wrong dates' });
  });

  it('says what was answered before, and when it is too late', async () => {
    const api = mockApi({ [PAGE]: sign({ status: 'declined', closedAt: '2026-12-01T10:00:00Z' }) });
    const { unmount } = open();
    expect(await screen.findByText(/You said no to this contract on /)).toBeInTheDocument();
    expect(screen.queryByRole('form')).not.toBeInTheDocument();
    unmount();
    api.set(PAGE, sign({ status: 'cancelled' }));
    open();
    expect(await screen.findByText('This can no longer be answered. Ask whoever sent it for a new link.')).toBeInTheDocument();
  });

  it('shows a paper that is only to read, with nothing to answer', async () => {
    mockApi({ [PAGE]: sign({ status: 'to-read' }) });
    open();
    expect(await screen.findByText(/boss@acme.com gives you this contract to read. There is nothing to sign./)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Download PDF' })).toBeInTheDocument();
    expect(screen.queryByRole('form')).not.toBeInTheDocument();
  });

  it('shows a signed copy to keep', async () => {
    mockApi({ [PAGE]: { kind: 'signed-copy', org: { name: 'Acme Corp', logo: null }, page: { paper } } });
    open();
    expect(await screen.findByText('A signed copy for you to keep.')).toBeInTheDocument();
    expect(screen.getByText(/Lan Lord, Owner, /)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Sign' })).not.toBeInTheDocument();
  });

  it('says why a link does not open', async () => {
    const api = mockApi({ [PAGE]: { status: 410, body: { error: 'Gone', status: 'expired' } } });
    const first = open();
    expect(await screen.findByText('The time to answer is over. Ask whoever sent it for a new one.')).toBeInTheDocument();
    first.unmount();
    api.set(PAGE, { status: 410, body: null });
    const second = open();
    expect(await screen.findByText('This link no longer works. Ask whoever sent it for a new one.')).toBeInTheDocument();
    second.unmount();
    api.set(PAGE, () => { throw new Error('offline'); });
    open();
    expect(await screen.findByText('This page could not be opened. Try again in a moment.')).toBeInTheDocument();
  });
});
