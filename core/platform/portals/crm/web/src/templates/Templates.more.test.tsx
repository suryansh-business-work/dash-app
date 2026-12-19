import { mockApi, renderPage, type ApiCall } from '@dashapp/platform-ui/testing';
import { uploadFile } from '@dashapp/platform-ui';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { definition, owner } from '../fixtures.ts';
import { starterMjml, type Template, type TemplateRow } from './api.ts';
import { CreateTemplateDialog } from './CreateTemplateDialog.tsx';
import { SendTestDialog } from './SendTestDialog.tsx';
import { TemplatesPage } from './TemplatesPage.tsx';

vi.setConfig({ testTimeout: 30_000 });

// CodeMirror needs a layout jsdom does not have: the editor is a plain text box here; uploads skip XMLHttpRequest.
vi.mock('@dashapp/platform-ui', async (importOriginal) => {
  const real = await importOriginal<typeof import('@dashapp/platform-ui')>();
  return {
    ...real,
    CodeEditor: ({ label, value, onChange, helperText }: { label: string; value: string; onChange?: (v: string) => void; helperText?: string }) => (
      <label>
        {label}
        <textarea aria-label={label} value={value} onChange={(e) => onChange?.(e.target.value)} />
        {helperText && <span>{helperText}</span>}
      </label>
    ),
    uploadFile: vi.fn(async (_org: string, file: File) => ({ id: 'f9', name: file.name, mime: file.type, size: file.size })),
  };
});

const T = '/api/o/acme/crm/email-templates';

const row = (over: Partial<TemplateRow> = {}): TemplateRow => ({
  id: 't1', version: 2, name: 'Diwali Offer', slug: 'diwali-offer', audience: 'any', subject: 'Hi {{ first_name }}', description: 'Festive', active: true,
  createdAt: '2026-10-01T10:00:00Z', updatedAt: '2026-10-02T10:00:00Z', ...over,
});

const MJML = '<mjml><mj-body><mj-section><mj-column><mj-text>Hi {{ first_name }} {{ shoe }}</mj-text></mj-column></mj-section></mj-body></mjml>';

const template = (over: Partial<Template> = {}): Template => ({
  ...row(), mjml: MJML, variables: [], images: [], attachments: [], createdBy: 'owner@acme.com', updatedBy: 'owner@acme.com',
  available: [{ key: 'first_name', description: "The lead's first name", sample: 'Asha' }, { key: 'company', description: 'Company', sample: 'Blue Cafe' }],
  ...over,
});

const rendered = { html: '<p>Hi Asha</p>', errors: [], detectedVariables: ['first_name', 'shoe'] };

/** A network failure that is not an `Error` (fetch rejects with a plain value). */
const offline = () => { throw 'offline'; }; // eslint-disable-line @typescript-eslint/only-throw-error -- the fallback message is under test

/** A response whose body arrives when the test says so. */
function slowResponse() {
  let settle: { resolve: (text: string) => void; reject: (e: unknown) => void } = { resolve: () => {}, reject: () => {} };
  const body = new Promise<string>((resolve, reject) => { settle = { resolve, reject }; });
  const response = new Response('{}', { status: 200 });
  Object.defineProperty(response, 'text', { value: () => body });
  return { response, settle: () => settle };
}

/** Reads a toast and closes it, so the next one can show. */
async function toast(text: string) {
  const alert = (await screen.findByText(text, { selector: '.MuiSnackbar-root .MuiAlert-message' })).closest('.MuiAlert-root') as HTMLElement;
  await userEvent.click(within(alert).getByRole('button', { name: 'Close', hidden: true }));
  await waitFor(() => expect(screen.queryByText(text, { selector: '.MuiSnackbar-root .MuiAlert-message' })).not.toBeInTheDocument());
}

const listPage = () => renderPage(<TemplatesPage title="Email templates" />, { session: owner, definition, path: '/o/acme/email-templates' });
const editorPage = () => renderPage(<TemplatesPage title="Email templates" />, { session: owner, definition, path: '/o/acme/email-templates/t1' });

describe('Template api', () => {
  it('reads the starter design', async () => {
    const api = mockApi({ [`GET ${T}/starter`]: { mjml: '<mjml/>' } });
    await expect(starterMjml('acme')).resolves.toEqual({ mjml: '<mjml/>' });
    expect(api.to(`GET ${T}/starter`)).toHaveLength(1);
  });
});

describe('Email templates list, more', () => {
  it('opens a template from its Edit button and from its row', async () => {
    const api = mockApi({ [`POST ${T}/table`]: { rows: [row()], total: 1, canManage: true }, [`GET ${T}/t1`]: template(), [`POST ${T}/preview`]: rendered });
    const first = listPage();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Diwali Offer' }));
    expect(await screen.findByDisplayValue('Diwali Offer')).toBeInTheDocument();
    expect(api.to(`GET ${T}/t1`)).toHaveLength(1);
    first.unmount();

    listPage();
    await userEvent.click(await screen.findByRole('row', { name: 'Open Diwali Offer' }));
    expect(await screen.findByDisplayValue('Diwali Offer')).toBeInTheDocument();
    expect(api.to(`GET ${T}/t1`)).toHaveLength(2);
  });

  it('shows an unknown audience as written and the hidden Created column on demand', async () => {
    mockApi({ [`POST ${T}/table`]: { rows: [row({ audience: 'vip' })], total: 1, canManage: true } });
    listPage();
    expect(await screen.findByText('vip')).toBeInTheDocument();
    expect(screen.queryByRole('columnheader', { name: /Created/ })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Columns' }));
    await userEvent.click(await screen.findByRole('menuitemcheckbox', { name: /Created/ }));
    await userEvent.keyboard('{Escape}');
    expect(await screen.findByRole('columnheader', { name: /Created/ })).toBeInTheDocument();
  });

  it('keeps a template when the delete is cancelled, and says when the delete failed without a reason', async () => {
    const api = mockApi({ [`POST ${T}/table`]: { rows: [row()], total: 1, canManage: true }, 'DELETE /api/o/acme/m/email-templates/t1': offline });
    listPage();
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Diwali Offer' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to('DELETE /api/o/acme/m/email-templates/t1')).toHaveLength(0);

    await userEvent.click(screen.getByRole('button', { name: 'Delete Diwali Offer' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Deleting failed')).toBeInTheDocument();
  });

  it('creates a template and opens it', async () => {
    const api = mockApi({
      [`POST ${T}/table`]: { rows: [], total: 0, canManage: true },
      [`POST ${T}`]: template({ id: 't9', name: 'Welcome' }),
      [`GET ${T}/t9`]: template({ id: 't9', name: 'Welcome' }),
      [`POST ${T}/preview`]: rendered,
    });
    listPage();
    await userEvent.click(await screen.findByRole('button', { name: 'New template' }));
    await userEvent.click(await screen.findByRole('button', { name: /Lead emails/ }));
    fireEvent.change(screen.getByLabelText(/^Name/), { target: { value: 'Welcome' } });
    fireEvent.change(screen.getByLabelText(/^Subject/), { target: { value: 'Hello' } });
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    expect(await screen.findByText('Template created')).toBeInTheDocument();
    expect(await screen.findByDisplayValue('Welcome')).toBeInTheDocument();
    expect(api.to(`GET ${T}/t9`)).toHaveLength(1);
  });
});

describe('New template dialog, more', () => {
  it('needs a slug when the name has no letters, and sends the description', async () => {
    const api = mockApi({ [`POST ${T}`]: offline });
    renderPage(<CreateTemplateDialog onClose={vi.fn()} onCreated={vi.fn()} />, { session: owner, definition });
    await userEvent.click(screen.getByRole('button', { name: /Static \/ no variables/ }));
    fireEvent.change(screen.getByLabelText(/^Name/), { target: { value: '!!!' } });
    fireEvent.change(screen.getByLabelText(/^Subject/), { target: { value: 'News' } });
    fireEvent.change(screen.getByLabelText('Description'), { target: { value: 'Monthly news' } });
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    expect(await screen.findByText('Slug is required.')).toBeInTheDocument();
    expect(api.to(`POST ${T}`)).toHaveLength(0);

    fireEvent.change(screen.getByLabelText('Slug'), { target: { value: 'news' } });
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    expect(await screen.findByText('Something went wrong')).toBeInTheDocument();
    expect(api.to(`POST ${T}`)[0]?.body).toMatchObject({ slug: 'news', description: 'Monthly news', audience: 'static' });
  });
});

describe('Template editor, more', () => {
  it('retries a failed load', async () => {
    const api = mockApi({ [`GET ${T}/t1`]: offline, [`POST ${T}/preview`]: rendered });
    editorPage();
    expect(await screen.findByText('Loading failed')).toBeInTheDocument();
    api.set(`GET ${T}/t1`, template());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByDisplayValue('Diwali Offer')).toBeInTheDocument();
  });

  it('asks before leaving the page with unsaved changes', async () => {
    mockApi({ [`GET ${T}/t1`]: template(), [`POST ${T}/preview`]: rendered });
    editorPage();
    await screen.findByDisplayValue('Diwali Offer');
    const clean = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(clean);
    expect(clean.defaultPrevented).toBe(false);
    fireEvent.change(screen.getByLabelText(/^Name/), { target: { value: 'Changed' } });
    const dirty = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(dirty);
    expect(dirty.defaultPrevented).toBe(true);
  });

  it('needs a subject and MJML, and saves the audience, description and active switch', async () => {
    const api = mockApi({
      [`GET ${T}/t1`]: template(),
      [`POST ${T}/preview`]: rendered,
      [`PUT ${T}/t1`]: offline,
    });
    editorPage();
    fireEvent.change(await screen.findByLabelText(/^Subject/), { target: { value: ' ' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'MJML' }), { target: { value: '' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Subject is required.')).toBeInTheDocument();
    expect(screen.getByText('The MJML is empty.')).toBeInTheDocument();
    expect(api.to(`PUT ${T}/t1`)).toHaveLength(0);

    fireEvent.change(screen.getByLabelText(/^Subject/), { target: { value: 'News' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'MJML' }), { target: { value: MJML } });
    fireEvent.change(screen.getByLabelText('Description'), { target: { value: 'For everyone' } });
    await userEvent.click(screen.getByRole('switch', { name: 'Active' }));
    await userEvent.click(screen.getByRole('combobox', { name: 'For' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Static / no variables' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Something went wrong')).toBeInTheDocument();
    expect(api.to(`PUT ${T}/t1`)[0]?.body).toMatchObject({ subject: 'News', description: 'For everyone', active: false, audience: 'static' });
  });

  it('keeps the template when the delete is cancelled or fails', async () => {
    const api = mockApi({
      [`GET ${T}/t1`]: template(),
      [`POST ${T}/preview`]: rendered,
      'DELETE /api/o/acme/m/email-templates/t1': { status: 409, body: { error: 'Someone else changed this record.' } },
    });
    editorPage();
    await screen.findByDisplayValue('Diwali Offer');
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete template' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to('DELETE /api/o/acme/m/email-templates/t1')).toHaveLength(0);

    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete template' })).getByRole('button', { name: 'Delete' }));
    await toast('Someone else changed this record.');

    api.set('DELETE /api/o/acme/m/email-templates/t1', offline);
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete template' })).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Deleting failed')).toBeInTheDocument();
    expect(screen.getByDisplayValue('Diwali Offer')).toBeInTheDocument();
  });
});

describe('MJML pane', () => {
  it('verifies clean MJML, closes the issues and reports a failed check', async () => {
    const api = mockApi({ [`GET ${T}/t1`]: template(), [`POST ${T}/preview`]: rendered });
    editorPage();
    await screen.findByDisplayValue('Diwali Offer');
    await userEvent.click(screen.getByRole('button', { name: 'Verify MJML' }));
    await toast('MJML looks good');

    api.set(`POST ${T}/preview`, { html: '<p>x</p>', errors: ['Bad tag'], detectedVariables: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Verify MJML' }));
    const alert = (await screen.findAllByText('1 MJML issue(s): Bad tag', { selector: '.MuiAlert-message' }))[0]!.closest('.MuiAlert-root') as HTMLElement;
    await userEvent.click(within(alert).getByRole('button', { name: 'Close', hidden: true }));
    await waitFor(() => expect(screen.queryAllByText('1 MJML issue(s): Bad tag', { selector: '.MuiAlert-message' })).toHaveLength(0));
    await toast('1 MJML issue(s)');

    api.set(`POST ${T}/preview`, { status: 500, body: { error: 'The renderer is down.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Verify MJML' }));
    await toast('The renderer is down.');
    api.set(`POST ${T}/preview`, offline);
    await userEvent.click(screen.getByRole('button', { name: 'Verify MJML' }));
    expect(await screen.findByText('Verifying failed')).toBeInTheDocument();
  });

  it('refuses an AI answer that is not MJML and a failed AI call', async () => {
    const api = mockApi({ [`GET ${T}/t1`]: template(), [`POST ${T}/preview`]: rendered, [`POST ${T}/ai`]: { mjml: 'Sorry, I cannot.' } });
    editorPage();
    await screen.findByDisplayValue('Diwali Offer');
    await userEvent.click(screen.getByRole('button', { name: 'Create / update with AI' }));
    fireEvent.change(await screen.findByLabelText('Prompt'), { target: { value: 'Shorter' } });
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    await toast('AI did not return MJML');
    expect((screen.getByRole('textbox', { name: 'MJML', hidden: true }) as HTMLTextAreaElement).value).toBe(MJML);

    api.set(`POST ${T}/ai`, offline);
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    await waitFor(() => expect(api.to(`POST ${T}/ai`)).toHaveLength(2));
    await toast('AI did not return MJML');
  });

  it('closes the AI box with Cancel or Escape, but not while the AI writes', async () => {
    const slow = slowResponse();
    mockApi({ [`GET ${T}/t1`]: template(), [`POST ${T}/preview`]: rendered, [`POST ${T}/ai`]: () => slow.response });
    editorPage();
    await screen.findByDisplayValue('Diwali Offer');
    await userEvent.click(screen.getByRole('button', { name: 'Create / update with AI' }));
    await screen.findByLabelText('Prompt');
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByLabelText('Prompt')).not.toBeInTheDocument());

    await userEvent.click(screen.getByRole('button', { name: 'Create / update with AI' }));
    await screen.findByLabelText('Prompt');
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByLabelText('Prompt')).not.toBeInTheDocument());

    await userEvent.click(screen.getByRole('button', { name: 'Create / update with AI' }));
    fireEvent.change(await screen.findByLabelText('Prompt'), { target: { value: 'Shorter' } });
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(await screen.findByRole('button', { name: 'Writing…' })).toBeDisabled();
    fireEvent.keyDown(screen.getByLabelText('Prompt'), { key: 'Escape' });
    expect(screen.getByLabelText('Prompt')).toBeInTheDocument();
    await act(async () => { slow.settle().resolve(JSON.stringify({ mjml: '<mjml><mj-body/></mjml>' })); });
    await waitFor(() => expect(screen.queryByLabelText('Prompt')).not.toBeInTheDocument());
    expect((screen.getByRole('textbox', { name: 'MJML' }) as HTMLTextAreaElement).value).toBe('<mjml><mj-body/></mjml>');
  });

  it('closes the image library with Close or Escape', async () => {
    mockApi({ [`GET ${T}/t1`]: template(), [`POST ${T}/preview`]: rendered });
    editorPage();
    await screen.findByDisplayValue('Diwali Offer');
    await userEvent.click(screen.getByRole('button', { name: 'Image library' }));
    const dialog = await screen.findByRole('dialog', { name: 'Image library' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Image library' })).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Image library' }));
    await screen.findByRole('dialog', { name: 'Image library' });
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Image library' })).not.toBeInTheDocument());
  });
});

describe('Preview pane', () => {
  it('says when the MJML gives no output, and when the preview fails', async () => {
    const api = mockApi({ [`GET ${T}/t1`]: template(), [`POST ${T}/preview`]: { html: '', errors: [], detectedVariables: [] } });
    const first = editorPage();
    expect(await screen.findByText('MJML produced no output')).toBeInTheDocument();
    first.unmount();

    api.set(`POST ${T}/preview`, { status: 500, body: { error: 'The renderer is down.' } });
    const second = editorPage();
    expect(await screen.findByText('The renderer is down.')).toBeInTheDocument();
    second.unmount();

    api.set(`POST ${T}/preview`, offline);
    editorPage();
    expect(await screen.findByText('The preview failed')).toBeInTheDocument();
  });

  it('ignores a preview that failed after a newer one started', async () => {
    const slow = slowResponse();
    let n = 0;
    const api = mockApi({
      [`GET ${T}/t1`]: template(),
      [`POST ${T}/preview`]: () => { n += 1; return n === 1 ? slow.response : rendered; },
    });
    editorPage();
    await screen.findByDisplayValue('Diwali Offer');
    await waitFor(() => expect(api.to(`POST ${T}/preview`)).toHaveLength(1));
    fireEvent.change(screen.getByRole('textbox', { name: 'MJML' }), { target: { value: MJML.replace('Hi', 'Hey') } });
    await waitFor(() => expect(api.to(`POST ${T}/preview`)).toHaveLength(2), { timeout: 3000 });
    await act(async () => { slow.settle().reject(new Error('Stale preview failed')); });
    expect(screen.queryByText('Stale preview failed')).not.toBeInTheDocument();
  });
});

describe('Variables panel, more', () => {
  it('declares a detected placeholder once and copies its placeholder', async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    mockApi({ [`GET ${T}/t1`]: template(), [`POST ${T}/preview`]: rendered });
    editorPage();
    await screen.findByDisplayValue('Diwali Offer');
    await userEvent.click(screen.getByRole('tab', { name: /Variables/ }));
    const detected = await screen.findByRole('region', { name: 'Detected in template' });
    await userEvent.click(within(detected).getByText('shoe'));
    expect(screen.getByLabelText('Value for shoe')).toBeInTheDocument();
    await userEvent.click(within(detected).getByText('shoe'));
    expect(screen.getAllByLabelText('Value for shoe')).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'Copy {{ shoe }} placeholder' }));
    expect(await screen.findByText('Copied {{ shoe }}')).toBeInTheDocument();
    expect(writeText).toHaveBeenCalledWith('{{ shoe }}');
  });
});

describe('Attachments, more', () => {
  const two = [
    { id: 'f8', name: 'menu.png', mime: 'image/png', size: 2048, url: 'u8' },
    { id: 'f9', name: 'map.png', mime: 'image/png', size: 1024, url: 'u9' },
  ];

  it('opens the file picker, skips an empty pick and refuses a file over 25 MB', async () => {
    mockApi({ [`GET ${T}/t1`]: template(), [`POST ${T}/preview`]: rendered });
    editorPage();
    await screen.findByDisplayValue('Diwali Offer');
    const input = screen.getByLabelText('Attachment file') as HTMLInputElement;
    const click = vi.spyOn(input, 'click').mockImplementation(() => {});
    await userEvent.click(screen.getByRole('button', { name: 'Add file' }));
    expect(click).toHaveBeenCalled();

    vi.mocked(uploadFile).mockClear();
    await act(async () => { fireEvent.change(input, { target: { files: [] } }); });
    expect(uploadFile).not.toHaveBeenCalled();
    const big = new File(['x'], 'huge.png', { type: 'image/png' });
    Object.defineProperty(big, 'size', { value: 26 * 1024 * 1024 });
    await act(async () => { fireEvent.change(input, { target: { files: [big] } }); });
    expect(await screen.findByText('Max 25MB per attachment.')).toBeInTheDocument();
    expect(uploadFile).not.toHaveBeenCalled();
  });

  it('shows a failed upload', async () => {
    mockApi({ [`GET ${T}/t1`]: template(), [`POST ${T}/preview`]: rendered });
    editorPage();
    await screen.findByDisplayValue('Diwali Offer');
    const input = screen.getByLabelText('Attachment file');
    vi.mocked(uploadFile).mockRejectedValueOnce(new Error('The file store is full.'));
    await act(async () => { fireEvent.change(input, { target: { files: [new File(['x'], 'a.png', { type: 'image/png' })] } }); });
    expect(await screen.findByText('The file store is full.')).toBeInTheDocument();
    vi.mocked(uploadFile).mockRejectedValueOnce('offline');
    await act(async () => { fireEvent.change(input, { target: { files: [new File(['x'], 'a.png', { type: 'image/png' })] } }); });
    expect(await screen.findByText('Uploading failed')).toBeInTheDocument();
  });

  it('removes one of two attachments and keeps the other', async () => {
    const api = mockApi({
      [`GET ${T}/t1`]: template({ attachments: two }),
      [`POST ${T}/preview`]: rendered,
      [`PUT ${T}/t1`]: (call: ApiCall) => template({ version: 3, attachments: two.filter((a) => (call.body as { attachmentIds: string[] }).attachmentIds.includes(a.id)) }),
    });
    editorPage();
    await screen.findByText('menu.png');
    await userEvent.click(screen.getByRole('button', { name: 'Remove menu.png' }));
    await waitFor(() => expect(screen.queryByText('menu.png')).not.toBeInTheDocument());
    expect(screen.getByText('map.png')).toBeInTheDocument();
    expect(api.to(`PUT ${T}/t1`)[0]?.body).toEqual({ attachmentIds: ['f9'], version: 2 });
  });

  it('keeps the list and the unsaved edits when saving an attachment fails', async () => {
    const api = mockApi({
      [`GET ${T}/t1`]: template(),
      [`POST ${T}/preview`]: rendered,
      [`PUT ${T}/t1`]: { status: 409, body: { error: 'Someone else changed this record.' } },
    });
    editorPage();
    fireEvent.change(await screen.findByLabelText(/^Name/), { target: { value: 'Renamed' } });
    await act(async () => { fireEvent.change(screen.getByLabelText('Attachment file'), { target: { files: [new File(['x'], 'menu.png', { type: 'image/png' })] } }); });
    expect(await screen.findByText('Someone else changed this record.')).toBeInTheDocument();
    expect(api.to(`PUT ${T}/t1`)[0]?.body).toEqual({ addAttachments: ['f9'], version: 2 });
    expect(screen.queryByText('menu.png')).not.toBeInTheDocument();
    expect(screen.getByLabelText(/^Name/)).toHaveValue('Renamed');
    expect(screen.getByText('Unsaved changes')).toBeInTheDocument();
  });
});

describe('Send test dialog, more', () => {
  function Harness({ onClose }: Readonly<{ onClose: () => void }>) {
    const [variables, setVariables] = useState([{ key: 'shoe', sample: '9' }]);
    return (
      <>
        <button type="button" onClick={() => setVariables([...variables, { key: 'size', sample: 'L' }])}>Add size</button>
        <SendTestDialog templateId="t1" dirty={false} variables={variables} onClose={onClose} />
      </>
    );
  }

  it('starts a variable added later empty, says Sent without a message and shows a failure without a reason', async () => {
    const api = mockApi({ [`POST ${T}/t1/send-test`]: offline });
    const onClose = vi.fn();
    renderPage(<Harness onClose={onClose} />, { session: owner, definition });
    fireEvent.click(screen.getByRole('button', { name: 'Add size', hidden: true }));
    expect(screen.getByLabelText('Value for shoe')).toHaveValue('9');
    expect(screen.getByLabelText('Value for size')).toHaveValue('');
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Something went wrong')).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();

    api.set(`POST ${T}/t1/send-test`, { ok: true, message: '' });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Sent')).toBeInTheDocument();
    expect(onClose).toHaveBeenCalled();
    expect(api.to(`POST ${T}/t1/send-test`)[1]?.body).toEqual({ to: 'owner@acme.com', vars: { shoe: '9', size: '' } });
  });
});
