import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { definition, LEGAL, lease, M, member, nda, owner, page, privacy, signedNda, unasked } from './fixtures.ts';
import { SignatureRequests } from './SignatureRequests.tsx';
import { addresses } from './schemas.ts';
import { AttachmentLine, SigningCard } from './Signing.tsx';

const upload = vi.hoisted(() => vi.fn());
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), uploadFile: upload }));

const asked = (values: object = {}, id = 'r1') => record({
  title: 'Vendor NDA', kind: 'document', document: 'd1', signerName: 'Asha Rao', signerEmail: 'asha@x.com', designation: 'Director', status: 'opened',
  sentAt: '2026-11-01T10:00:00Z', openedAt: '2026-11-02T10:00:00Z', expiresAt: '2026-12-01T18:29:59Z', reminders: 1, ...values,
}, { id });
const STANDING = `GET ${LEGAL}/documents/d1/signing`;
const card = (session = member, doc = nda, onChanged = vi.fn()) => {
  renderPage(<SigningCard module="documents" record={doc} onChanged={onChanged} />, { definition, session });
  return onChanged;
};
const last = () => screen.getAllByRole('dialog').at(-1)!;

describe('The signing of a record', () => {
  it('reads addresses from any kind of list', () => {
    expect(addresses(' a@x.com, b@x.com;c@x.com\n d@x.com ')).toEqual(['a@x.com', 'b@x.com', 'c@x.com', 'd@x.com']);
  });

  it('asks several people to sign and says who was left out', async () => {
    const api = mockApi({ [STANDING]: unasked, [`POST ${LEGAL}/documents/d1/ask`]: { asked: 2, skipped: 1, record: nda } });
    const onChanged = card();
    expect(await screen.findByText('Nobody has signed or been asked yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Stop signing' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask to sign' }));
    const first = within(last()).getByRole('group', { name: 'Signer 1' });
    fireEvent.change(within(first).getByLabelText('Name'), { target: { value: 'Asha Rao' } });
    fireEvent.change(within(first).getByLabelText('Email'), { target: { value: 'asha@x.com' } });
    fireEvent.change(within(first).getByLabelText('Signs as'), { target: { value: 'Director' } });
    await userEvent.click(within(last()).getByRole('button', { name: 'Add a signer' }));
    const second = within(last()).getByRole('group', { name: 'Signer 2' });
    fireEvent.change(within(second).getByLabelText('Name'), { target: { value: 'Ravi' } });
    fireEvent.change(within(second).getByLabelText('Email'), { target: { value: 'ASHA@x.com' } });
    await userEvent.click(within(last()).getByRole('button', { name: 'Send' }));
    expect(await within(second).findByText('This person is listed twice')).toBeInTheDocument();
    fireEvent.change(within(second).getByLabelText('Email'), { target: { value: 'ravi@x.com' } });
    fireEvent.change(within(last()).getByLabelText('Message'), { target: { value: 'Please sign' } });
    fireEvent.change(within(last()).getByLabelText('Days to answer'), { target: { value: '' } });
    await userEvent.click(within(last()).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Asked 2 people. 1 person had accepted or been asked already.')).toBeInTheDocument();
    expect(onChanged).toHaveBeenCalledWith(nda);
    expect(api.to(`POST ${LEGAL}/documents/d1/ask`)[0]?.body).toEqual({
      people: [{ name: 'Asha Rao', email: 'asha@x.com', designation: 'Director' }, { name: 'Ravi', email: 'ravi@x.com', designation: '' }], everyone: false, message: 'Please sign', readOnly: false,
    });
  });

  it('gives a document only to read, and takes it back', async () => {
    const reader = asked({ status: 'to-read' });
    const api = mockApi({ [STANDING]: { ...unasked, requests: [reader] }, [`POST ${LEGAL}/documents/d1/ask`]: { asked: 1, skipped: 0, record: nda }, [`POST ${LEGAL}/signature-requests/r1/cancel`]: asked({ status: 'cancelled' }) });
    card();
    expect(await screen.findByText('To read')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Remind asha@x.com' })).not.toBeInTheDocument();
    for (const [answer, said] of [[{ asked: 1, skipped: 0 }, 'Sent to 1 person.'], [{ asked: 0, skipped: 1 }, 'Sent to 0 people. 1 person had it already.']] as const) {
      api.set(`POST ${LEGAL}/documents/d1/ask`, { ...answer, record: nda });
      await userEvent.click(screen.getByRole('button', { name: 'Ask to sign' }));
      fireEvent.change(within(last()).getByLabelText('Name'), { target: { value: 'Asha' } });
      fireEvent.change(within(last()).getByLabelText('Email'), { target: { value: 'asha@x.com' } });
      await userEvent.click(within(last()).getByLabelText('Only to read: nobody signs, and you can take it back'));
      await userEvent.click(within(last()).getByRole('button', { name: 'Send' }));
      expect(await screen.findByText(said)).toBeInTheDocument();
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    expect(api.to(`POST ${LEGAL}/documents/d1/ask`)[0]?.body).toMatchObject({ readOnly: true, expiresInDays: null });
    await userEvent.click(screen.getByRole('button', { name: 'Take back from asha@x.com' }));
    expect(within(last()).getByText('asha@x.com can no longer read it.')).toBeInTheDocument();
    await userEvent.click(within(last()).getByRole('button', { name: 'Take back' }));
    await waitFor(() => expect(api.to(`POST ${LEGAL}/signature-requests/r1/cancel`)).toHaveLength(1));
  });

  it('shows what the server refuses beside each signer', async () => {
    const fields = { 'people.0.email': 'This person has already signed', expiresInDays: 'Between 1 and 90 days' };
    mockApi({ [STANDING]: unasked, [`POST ${LEGAL}/documents/d1/ask`]: { status: 422, body: { error: 'Check', fields } } });
    card();
    await userEvent.click(await screen.findByRole('button', { name: 'Ask to sign' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Name is required')).toBeInTheDocument();
    expect(screen.getByText('Email is required')).toBeInTheDocument();
    fireEvent.change(within(last()).getByLabelText('Name'), { target: { value: 'Asha' } });
    fireEvent.change(within(last()).getByLabelText('Email'), { target: { value: 'asha@x.com' } });
    await userEvent.click(within(last()).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('This person has already signed')).toBeInTheDocument();
    expect(screen.getByText('Between 1 and 90 days')).toBeInTheDocument();
    await userEvent.click(within(last()).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('asks addresses or everyone to accept a policy, which only owners and admins may', async () => {
    const at = `${LEGAL}/policies/p1`;
    const api = mockApi({ [`GET ${at}/signing`]: unasked, [`POST ${at}/ask`]: { asked: 1, skipped: 0, record: privacy } });
    const policy = (session = owner) => renderPage(<SigningCard module="policies" record={privacy} onChanged={() => {}} />, { definition, session });
    const { unmount } = policy(member);
    expect(await screen.findByText('Nobody was asked by email yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Ask people' })).not.toBeInTheDocument();
    unmount();
    policy();
    await userEvent.click(await screen.findByRole('button', { name: 'Ask people' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Add at least one person')).toBeInTheDocument();
    fireEvent.change(within(last()).getByLabelText('Email addresses'), { target: { value: 'a@x.com\nb@x.com' } });
    await userEvent.click(within(last()).getByLabelText('Everyone in Acme Corp'));
    await userEvent.click(within(last()).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Asked 1 person.')).toBeInTheDocument();
    expect(api.to(`POST ${at}/ask`)[0]?.body).toEqual({ people: [{ email: 'a@x.com' }, { email: 'b@x.com' }], everyone: true, message: '', expiresInDays: 30, readOnly: false });
  });

  it('opens the form with 30 days when the standing did not load', async () => {
    mockApi({ [STANDING]: { status: 500, body: { error: 'Signing is down' } } });
    card();
    expect(await screen.findByText('Signing is down')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask to sign' }));
    expect(within(last()).getByLabelText('Days to answer')).toHaveValue(30);
  });

  it('lists who signed here and who was asked, with evidence', async () => {
    const signatories = [
      { fullName: 'Nisha Rao', designation: 'Counsel', initials: 'NR', email: 'nisha@acme.com', signedAt: '2026-11-02T10:00:00Z' },
      { fullName: 'Asha Rao', designation: 'Director', initials: 'AR', email: 'Asha@x.com' },
    ];
    const requests = [
      asked(),
      asked({ signerName: '', signerEmail: 'ravi@x.com', designation: '', status: 'declined', declineReason: 'Wrong dates', closedAt: '2026-11-03T10:00:00Z', reminders: null, openedAt: null }, 'r2'),
      asked({ signerEmail: 'done@x.com', status: 'signed', signedName: 'Done Person', method: 'draw', ip: '10.0.0.1', userAgent: 'Firefox' }, 'r3'),
    ];
    mockApi({ [STANDING]: { ...unasked, signatories, requests } });
    card();
    expect(await screen.findByText(/Nisha Rao \(Counsel, NR\) — signed here/)).toBeInTheDocument();
    expect(screen.queryByText(/not signed yet/)).not.toBeInTheDocument();
    expect(screen.getByText(/asha@x.com · Director · answer by/)).toBeInTheDocument();
    expect(screen.getByText('Why: Wrong dates')).toBeInTheDocument();
    expect(screen.getByText('10.0.0.1')).toBeInTheDocument();
    expect(screen.getByText('Drawn')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Remind asha@x.com' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Remind ravi@x.com' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Take off ravi@x.com' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Take off done@x.com' })).not.toBeInTheDocument();
  });

  it('reminds a person and shows why it could not', async () => {
    const api = mockApi({
      [STANDING]: { ...unasked, requests: [asked()] },
      [`POST ${LEGAL}/signature-requests/r1/remind`]: { status: 409, body: { error: 'Wait a day between reminders' } },
      [`GET ${M}/documents/d1`]: { ...nda, version: 9 },
    });
    const onChanged = card();
    await userEvent.click(await screen.findByRole('button', { name: 'Remind asha@x.com' }));
    expect(await screen.findByText('Wait a day between reminders')).toBeInTheDocument();
    api.set(`POST ${LEGAL}/signature-requests/r1/remind`, asked());
    await userEvent.click(screen.getByRole('button', { name: 'Remind asha@x.com' }));
    expect(await screen.findByText('Reminded asha@x.com.')).toBeInTheDocument();
    await waitFor(() => expect(onChanged).toHaveBeenCalledWith({ ...nda, version: 9 }));
  });

  it('takes a person off after a warning, and keeps the record when it cannot be read again', async () => {
    const api = mockApi({ [STANDING]: { ...unasked, requests: [asked()] }, [`POST ${LEGAL}/signature-requests/r1/cancel`]: asked({ status: 'cancelled' }) });
    const onChanged = card();
    await userEvent.click(await screen.findByRole('button', { name: 'Take off asha@x.com' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Take off asha@x.com' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Take off' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledWith(nda));
    expect(api.to(`POST ${LEGAL}/signature-requests/r1/cancel`)).toHaveLength(1);
  });

  it('lets owners and admins stop signing', async () => {
    const signatories = [{ fullName: 'Asha', designation: 'Director', initials: 'A', email: 'asha@x.com' }];
    const api = mockApi({ [STANDING]: { ...unasked, signatories, requests: [asked()] }, [`POST ${LEGAL}/documents/d1/signing/stop`]: nda });
    const onChanged = card(owner);
    await userEvent.click(await screen.findByRole('button', { name: 'Stop signing' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Stop signing' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Stop signing' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledWith(nda));
    expect(api.to(`POST ${LEGAL}/documents/d1/signing/stop`)).toHaveLength(1);
  });

  it('sends the signed copy to others', async () => {
    const api = mockApi({ [STANDING]: { ...unasked, signed: true }, [`POST ${LEGAL}/documents/d1/share`]: { sent: 2 } });
    card(member, signedNda);
    expect(screen.queryByRole('button', { name: 'Ask to sign' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send the copy' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Send the copy' }));
    fireEvent.change(within(last()).getByLabelText('Email addresses'), { target: { value: 'a@x.com b' } });
    await userEvent.click(within(last()).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('b is not an email address')).toBeInTheDocument();
    fireEvent.change(within(last()).getByLabelText('Email addresses'), { target: { value: 'a@x.com b@x.com' } });
    fireEvent.change(within(last()).getByLabelText('Message'), { target: { value: 'For your files' } });
    await userEvent.click(within(last()).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Sent to 2 people.')).toBeInTheDocument();
    expect(api.to(`POST ${LEGAL}/documents/d1/share`)[0]?.body).toEqual({ to: ['a@x.com', 'b@x.com'], message: 'For your files' });
  });
});

describe('The file people sign', () => {
  beforeEach(() => upload.mockReset());
  const withFile = record({ ...lease.values, attachment: { id: 'f9', name: 'lease.pdf', mime: 'application/pdf', size: 9 } }, { id: 'c1', version: 6 });
  const line = (c = lease, locked = false, onChanged = vi.fn()) => {
    renderPage(<AttachmentLine module="contracts" record={c} locked={locked} onChanged={onChanged} />, { definition, session: member });
    return onChanged;
  };

  it('attaches a file, or says why not', async () => {
    const api = mockApi({ [`PUT ${LEGAL}/contracts/c1/attachment`]: withFile });
    upload.mockRejectedValueOnce(new Error('The file is too large')).mockResolvedValueOnce({ id: 'f9' });
    const onChanged = line();
    const input = screen.getByLabelText('File to sign');
    const pdf = new File(['x'], 'lease.pdf', { type: 'application/pdf' });
    expect(screen.getByText('None attached')).toBeInTheDocument();
    fireEvent.change(input, { target: { files: [pdf] } });
    expect(await screen.findByText('The file is too large')).toBeInTheDocument();
    fireEvent.change(input, { target: { files: [pdf] } });
    await waitFor(() => expect(onChanged).toHaveBeenCalledWith(withFile));
    expect(upload).toHaveBeenLastCalledWith('acme', pdf, { module: 'contracts', field: 'attachment' });
    expect(api.to(`PUT ${LEGAL}/contracts/c1/attachment`)[0]?.body).toEqual({ attachment: { id: 'f9' }, version: 2 });
  });

  it('takes the file off', async () => {
    const api = mockApi({ [`PUT ${LEGAL}/contracts/c1/attachment`]: lease });
    const onChanged = line(withFile);
    expect(screen.getByRole('link', { name: 'lease.pdf' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Take it off' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledWith(lease));
    expect(api.to(`PUT ${LEGAL}/contracts/c1/attachment`)[0]?.body).toEqual({ attachment: null, version: 6 });
  });

  it('cannot change once people were asked', () => {
    mockApi({});
    line(withFile, true);
    expect(screen.queryByRole('button', { name: 'Take it off' })).not.toBeInTheDocument();
    expect(screen.queryByLabelText('File to sign')).not.toBeInTheDocument();
  });
});

describe('Signature requests', () => {
  it('lists everyone asked, opens one and takes the person off', async () => {
    const off = asked({ status: 'cancelled' });
    const api = mockApi({
      [`GET ${M}/signature-requests`]: page([asked()]),
      [`GET ${M}/signature-requests/r1`]: off,
      [`POST ${LEGAL}/signature-requests/r1/cancel`]: off,
    });
    renderPage(<SignatureRequests title="Signature requests" />, { definition, session: member });
    await userEvent.click(await screen.findByText('Vendor NDA'));
    expect(await screen.findByRole('link', { name: 'Open “Vendor NDA”' })).toHaveAttribute('href', '/o/acme/documents?open=d1');
    await userEvent.click(screen.getByRole('button', { name: 'Take off asha@x.com' }));
    await userEvent.click(within(last()).getByRole('button', { name: 'Take off' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Take off asha@x.com' })).not.toBeInTheDocument());
    await waitFor(() => expect(api.to(`GET ${M}/signature-requests`).length).toBeGreaterThan(1));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toHaveTextContent('Take this person off?'));
  });

  it('says where to ask when nobody was', async () => {
    mockApi({ [`GET ${M}/signature-requests`]: page([]) });
    renderPage(<SignatureRequests title="Signature requests" />, { definition, session: member });
    expect(await screen.findByText('Nobody has been asked yet. Open a document, contract or policy to ask people.')).toBeInTheDocument();
  });
});
