import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { DocumentDetail, Documents, LOCKED } from './Documents.tsx';
import { definition, LEGAL, M, member, nda, page, signedNda, unasked } from './fixtures.ts';
import { categoryOfType } from './schemas.ts';
import { fakeCanvas, fakePictures, png } from './testkit.tsx';

const upload = vi.hoisted(() => vi.fn());
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), uploadFile: upload, RichTextEditor: (await import('./testkit.tsx')).PlainEditor }));

const list = () => renderPage(<Documents title="Documents" />, { definition, session: member });
const detail = (doc = nda) => renderPage(<DocumentDetail document={doc} onClose={() => {}} onChanged={() => {}} />, { definition, session: member });
const version = record({ title: 'Vendor NDA', document: 'd1', versionNo: 1, content: 'Old secrets.', editedBy: 'boss@acme.com' }, { id: 'v1' });

describe('Documents', () => {
  it('files a known type under its group', () => {
    expect(categoryOfType('Privacy Policy')).toBe('website');
    expect(categoryOfType('Offer Letter')).toBe('employment');
    expect(categoryOfType('Something else')).toBeUndefined();
  });

  it('lists documents and says so when there are none', async () => {
    mockApi({ [`GET ${M}/documents`]: page([]) });
    list();
    expect(await screen.findByText('No documents yet. Create the first one.')).toBeInTheDocument();
  });

  it('edits, signs and switches a document on or off from its row', async () => {
    const off = record({ ...nda.values, title: 'Old lease', active: false }, { id: 'd3', version: 2 });
    const done = record({ ...signedNda.values, title: 'Signed lease' }, { id: 'd4' });
    const api = mockApi({
      [`GET ${M}/documents`]: page([nda, off, done]),
      [`PUT ${LEGAL}/documents/d1`]: { ...nda, version: 5 },
      [`POST ${LEGAL}/documents/d1/active`]: { status: 409, body: { error: 'Somebody changed it' } },
      [`POST ${LEGAL}/documents/d3/active`]: { ...off, version: 3 },
    });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Vendor NDA' }));
    const form = screen.getByRole('dialog', { name: 'Edit document' });
    await userEvent.type(within(form).getByLabelText('Document name'), ' v2');
    await userEvent.click(within(form).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${LEGAL}/documents/d1`)[0]?.body).toMatchObject({ title: 'Vendor NDA v2', version: 4 });
    expect(api.to(`GET ${M}/documents`)).toHaveLength(2);

    await userEvent.click(await screen.findByRole('button', { name: 'Switch on Old lease' }));
    expect(api.to(`POST ${LEGAL}/documents/d3/active`)[0]?.body).toEqual({ active: true, version: 2 });
    await waitFor(() => expect(api.to(`GET ${M}/documents`)).toHaveLength(3));
    await userEvent.click(await screen.findByRole('button', { name: 'Switch off Vendor NDA' }));
    expect(await screen.findByText('Somebody changed it')).toBeInTheDocument();

    expect(screen.getByRole('button', { name: 'Edit Signed lease' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Sign Signed lease' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Edit Vendor NDA' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Sign Vendor NDA' }));
    expect(screen.getByRole('dialog')).toHaveTextContent('Sign');
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows the error of a list that failed to load', async () => {
    mockApi({ [`GET ${M}/documents`]: { status: 500, body: { error: 'The database is down' } } });
    list();
    expect(await screen.findByText('The database is down')).toBeInTheDocument();
  });

  it('checks a new document and creates it with its type and category', async () => {
    const api = mockApi({
      [`GET ${M}/documents`]: page([]),
      [`POST ${LEGAL}/documents`]: nda,
      [`GET ${LEGAL}/documents/d1/versions`]: { items: [] },
    });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New document' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create document' }));
    expect(await within(dialog).findByText('Document name is required')).toBeInTheDocument();
    expect(within(dialog).getByText('Document type is required')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Document name'), 'Vendor NDA');
    await userEvent.type(within(dialog).getByLabelText('Document type'), 'Offer Letter');
    fireEvent.change(within(dialog).getByLabelText('Content'), { target: { value: '<p>Both sides keep secrets.</p>' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create document' }));
    expect(await screen.findByText('No edits yet — this is the original version.')).toBeInTheDocument();
    expect(api.to(`POST ${LEGAL}/documents`)[0]?.body).toEqual({
      title: 'Vendor NDA', documentType: 'Offer Letter', category: 'employment', description: '', content: '<p>Both sides keep secrets.</p>',
    });
  });

  it('shows the update history and saves an edit with its version', async () => {
    const api = mockApi({
      [`GET ${LEGAL}/documents/d1/versions`]: { items: [version] },
      [`PUT ${LEGAL}/documents/d1`]: { ...nda, version: 5 },
    });
    detail();
    expect(await screen.findByText('Old secrets.')).toBeInTheDocument();
    expect(screen.getByText(/replaced .* by boss@acme.com/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    const form = screen.getAllByRole('dialog').at(-1)!;
    const name = within(form).getByLabelText('Document name');
    await userEvent.clear(name);
    await userEvent.click(within(form).getByRole('button', { name: 'Save' }));
    expect(await within(form).findByText('Title is required')).toBeInTheDocument();
    await userEvent.type(name, 'Vendor NDA v2');
    await userEvent.click(within(form).getByRole('button', { name: 'Save' }));
    await screen.findByRole('button', { name: 'Edit' });
    expect(api.to(`PUT ${LEGAL}/documents/d1`)[0]?.body).toMatchObject({ title: 'Vendor NDA v2', version: 4 });
  });

  it('locks a signed document: no edit, no second signature', async () => {
    const signatories = [{ fullName: 'Nisha Rao', designation: 'Counsel', initials: 'NR', email: 'nisha@acme.com', signedAt: '2026-11-02T10:00:00Z' }];
    mockApi({ [`GET ${LEGAL}/documents/d1/versions`]: { items: [] }, [`GET ${LEGAL}/documents/d1/signing`]: { ...unasked, signed: true, signatories } });
    detail(signedNda);
    expect(await screen.findByText(LOCKED)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Edit' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Sign' })).toBeDisabled();
    expect(await screen.findByText(/Nisha Rao \(Counsel, NR\) — signed here/)).toBeInTheDocument();
    expect(screen.queryByLabelText('File to sign')).not.toBeInTheDocument();
  });

  it('clones, switches off and deletes after a warning', async () => {
    const api = mockApi({
      [`GET ${LEGAL}/documents/d1/versions`]: { items: [] },
      [`POST ${LEGAL}/documents/d1/clone`]: record({ ...nda.values, title: 'Copy of Vendor NDA' }, { id: 'd2' }),
      [`POST ${LEGAL}/documents/d1/active`]: record({ ...nda.values, active: false }, { id: 'd1', version: 5 }),
      [`DELETE ${LEGAL}/delete/documents/d1`]: { status: 204 },
    });
    detail();
    await userEvent.click(await screen.findByLabelText('Active'));
    expect(api.to(`POST ${LEGAL}/documents/d1/active`)[0]?.body).toEqual({ active: false, version: 4 });
    expect(await screen.findByText('Inactive')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    const confirm = screen.getAllByRole('dialog').at(-1)!;
    expect(within(confirm).getByText('This permanently deletes “Vendor NDA” and its history.')).toBeInTheDocument();
    await userEvent.click(within(confirm).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${LEGAL}/delete/documents/d1`)).toHaveLength(1));
    expect(api.to(`DELETE ${LEGAL}/delete/documents/d1`)[0]?.query.get('version')).toBe('5');
  });

  it('opens the copy after a clone', async () => {
    mockApi({
      [`GET ${LEGAL}/documents/d1/versions`]: { items: [] },
      [`GET ${LEGAL}/documents/d2/versions`]: { items: [] },
      [`POST ${LEGAL}/documents/d1/clone`]: record({ ...nda.values, title: 'Copy of Vendor NDA' }, { id: 'd2' }),
    });
    detail();
    await userEvent.click(await screen.findByRole('button', { name: 'Clone' }));
    expect(await screen.findByRole('heading', { name: 'Copy of Vendor NDA' })).toBeInTheDocument();
  });

  it('opens a listed document, follows its changes and closes it; a new one can be cancelled', async () => {
    mockApi({
      [`GET ${M}/documents`]: page([nda]),
      [`GET ${LEGAL}/documents/d1/versions`]: { items: [] },
      [`GET ${LEGAL}/documents/d2/versions`]: { items: [] },
      [`POST ${LEGAL}/documents/d1/clone`]: record({ ...nda.values, title: 'Copy of Vendor NDA' }, { id: 'd2' }),
    });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New document' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByText('Vendor NDA'));
    expect(await screen.findByRole('heading', { name: 'Vendor NDA' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Clone' }));
    expect(await screen.findByRole('heading', { name: 'Copy of Vendor NDA' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('takes a type of its own and a category picked by hand', async () => {
    const api = mockApi({ [`GET ${M}/documents`]: page([]), [`POST ${LEGAL}/documents`]: nda, [`GET ${LEGAL}/documents/d1/versions`]: { items: [] } });
    list();
    await userEvent.click(await screen.findByRole('button', { name: 'New document' }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Document name'), { target: { value: 'House rules' } });
    const type = within(dialog).getByLabelText('Document type');
    await userEvent.type(type, 'Offer Lett{ArrowDown}{Enter}');
    expect(type).toHaveValue('Offer Letter');
    await userEvent.click(within(dialog).getByText('Employment and HR'));
    await userEvent.click(await screen.findByText('Minutes and internal', { selector: 'li' }));
    await userEvent.clear(type);
    // Enter on a type of its own keeps it and submits the form.
    await userEvent.type(type, 'Rules{Enter}');
    await waitFor(() => expect(api.to(`POST ${LEGAL}/documents`)).toHaveLength(1));
    expect(api.to(`POST ${LEGAL}/documents`)[0]?.body).toEqual({ title: 'House rules', documentType: 'Rules', category: 'internal', description: '', content: '' });
  });

  it('shows a bare document with dashes, its description and every wording', async () => {
    const bare = record({ title: 'Blank', description: 'Nothing here yet', active: false, signatories: '[]' }, { id: 'd1' });
    const old = record({ content: '' }, { id: 'v2' });
    const signatories = [{ fullName: 'Ravi', designation: 'CEO', initials: 'R', email: 'r@x.com' }];
    mockApi({ [`GET ${LEGAL}/documents/d1/versions`]: { items: [old] }, [`GET ${LEGAL}/documents/d1/signing`]: { ...unasked, signatories } });
    detail(bare);
    expect(screen.getAllByLabelText('Loading')).toHaveLength(2);
    expect(await screen.findByText(/Version — · replaced .* by someone/)).toBeInTheDocument();
    expect(screen.getByText('Nothing here yet')).toBeInTheDocument();
    expect(screen.getByText('No content yet.')).toBeInTheDocument();
    expect(screen.getByText('Inactive')).toBeInTheDocument();
    expect(await screen.findByText(/Ravi \(CEO, R\) — not signed yet/)).toBeInTheDocument();
    expect(screen.getByText('No wording.')).toBeInTheDocument();
    expect(screen.getAllByText('—').length).toBeGreaterThanOrEqual(4);
    expect(screen.getByLabelText('Active')).not.toBeChecked();
  });

  it('shows a failed history and a failed action', async () => {
    mockApi({
      [`GET ${LEGAL}/documents/d1/versions`]: { status: 500, body: { error: 'History is down' } },
      [`POST ${LEGAL}/documents/d1/clone`]: { status: 409, body: { error: 'Cannot clone now' } },
    });
    detail();
    expect(await screen.findByText('History is down')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Clone' }));
    expect(await screen.findByText('Cannot clone now')).toBeInTheDocument();
  });

  it('prints the wording safely, copies it, and does nothing when the window is blocked', async () => {
    mockApi({ [`GET ${LEGAL}/documents/d1/versions`]: { items: [] } });
    const write = vi.fn();
    const win = { document: { write, close: vi.fn() }, print: vi.fn() };
    const open = vi.spyOn(window, 'open').mockReturnValueOnce(win as unknown as Window).mockReturnValueOnce(null);
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    detail(record({ ...nda.values, title: 'A & B <"x">', content: 'Line > one' }, { id: 'd1' }));
    await userEvent.click(screen.getByRole('button', { name: 'Print' }));
    expect(write.mock.calls[0]?.[0]).toContain('<h1>A &amp; B &lt;&quot;x&quot;&gt;</h1><p>Line &gt; one</p>');
    expect(win.print).toHaveBeenCalledOnce();
    await userEvent.click(screen.getByRole('button', { name: 'Print' }));
    expect(open).toHaveBeenCalledTimes(2);
    expect(write).toHaveBeenCalledOnce();
    await userEvent.click(screen.getByRole('button', { name: 'Copy text' }));
    expect(writeText).toHaveBeenCalledWith('Line > one');
  });

  it('opens and cancels the edit, sign and delete dialogs, and signs', async () => {
    mockApi({ [`GET ${LEGAL}/documents/d1/versions`]: { items: [] } });
    const onChanged = vi.fn();
    renderPage(<DocumentDetail document={nda} onClose={() => {}} onChanged={onChanged} />, { definition, session: member });
    for (const [button, title] of [['Edit', 'Edit document'], ['Sign', 'Sign “Vendor NDA”'], ['Delete', 'Delete document?']] as const) {
      await userEvent.click(screen.getByRole('button', { name: button }));
      const dialog = screen.getAllByRole('dialog').at(-1)!;
      expect(within(dialog).getByText(title)).toBeInTheDocument();
      await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    }
    expect(onChanged).not.toHaveBeenCalled();
  });

  it('locks the document once it is signed', async () => {
    fakeCanvas();
    fakePictures();
    upload.mockResolvedValue({ id: 'f1', name: 'sig.png', mime: 'image/png', size: 3 });
    mockApi({ [`GET ${LEGAL}/documents/d1/versions`]: { items: [] }, [`POST ${LEGAL}/sign/documents/d1`]: signedNda });
    const onChanged = vi.fn();
    renderPage(<DocumentDetail document={nda} onClose={() => {}} onChanged={onChanged} />, { definition, session: member });
    await userEvent.click(screen.getByRole('button', { name: 'Sign' }));
    const sign = screen.getAllByRole('dialog').at(-1)!;
    fireEvent.change(within(sign).getByLabelText('Designation'), { target: { value: 'Counsel' } });
    await userEvent.click(within(sign).getByRole('tab', { name: 'Upload' }));
    fireEvent.change(within(sign).getByLabelText('Signature image'), { target: { files: [png()] } });
    await userEvent.click(within(sign).getByRole('button', { name: 'Sign' }));
    expect(await screen.findByText(LOCKED)).toBeInTheDocument();
    expect(onChanged).toHaveBeenCalledWith(signedNda);
  });
});
