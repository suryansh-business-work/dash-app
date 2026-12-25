import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { RequestDialog } from './RequestDialog.tsx';
import { TestLogDialog } from './TestLogDialog.tsx';
import { ExportDialog, ImportDialog } from './TransferDialogs.tsx';
import type { Connection, TestEntry } from './types.ts';
import { UploadDialog } from './UploadDialog.tsx';

const connection: Connection = {
  id: 'c1',
  provider: 'bunny-storage',
  slot: 'storage',
  name: ' Sales  Files! ',
  config: {},
  secretKeys: [],
  portals: [],
  isDefault: true,
  active: true,
  inUse: true,
  status: 'connected',
  statusMessage: null,
  account: null,
  tokenExpiresAt: null,
  lastTest: null,
  createdAt: null,
  version: 1,
  readable: true,
};

/** The names of the files the page saved, and what each held. */
let saved: { name: string; data: unknown }[] = [];

beforeEach(() => {
  saved = [];
  let last: Blob | null = null;
  URL.createObjectURL = vi.fn((blob: Blob) => {
    last = blob;
    return 'blob:file';
  });
  URL.revokeObjectURL = vi.fn();
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
    const blob = last!;
    saved.push({ name: this.download, data: blob });
  });
});

const savedJson = async (i = 0) => JSON.parse(await (saved[i]!.data as Blob).text()) as unknown;
const day = () => new Date().toISOString().slice(0, 10);

describe('Download', () => {
  it('downloads every connection without keys', async () => {
    const api = mockApi({ 'POST /api/o/acme/connections/export': { format: 'dashapp.integrations', connections: [] } });
    const onClose = vi.fn();
    renderPage(<ExportDialog org="acme" count={3} onClose={onClose} />);
    expect(screen.getByRole('heading', { name: 'Download all 3 connections' })).toBeInTheDocument();
    expect(screen.getByText(/Without keys, each uploaded connection asks for them again/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Download' }));
    await vi.waitFor(() => expect(onClose).toHaveBeenCalledOnce());
    expect(api.to('POST /api/o/acme/connections/export')[0]?.body).toEqual({ ids: [], passphrase: '', code: '' });
    expect(saved[0]?.name).toBe(`integrations-acme-all-${day()}.json`);
    expect(await savedJson()).toEqual({ format: 'dashapp.integrations', connections: [] });
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:file');
  });

  it('seals the keys of one connection with a passphrase typed twice', async () => {
    const api = mockApi({ 'POST /api/o/acme/connections/export': { connections: [1] } });
    const onClose = vi.fn();
    renderPage(<ExportDialog org="acme" only={connection} count={3} onClose={onClose} />);
    expect(screen.getByRole('heading', { name: 'Download Sales Files!' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('switch', { name: 'Include keys and tokens' }));
    const download = screen.getByRole('button', { name: 'Download' });

    // Too short, then the second differs.
    await userEvent.type(screen.getByLabelText(/^Passphrase(?! again)/), 'short');
    await userEvent.click(download);
    expect(await screen.findByText('Use at least 10 characters.')).toBeInTheDocument();
    expect(screen.getByLabelText(/^Passphrase(?! again)/)).toHaveAttribute('aria-invalid', 'true');
    expect(api.to('POST /api/o/acme/connections/export')).toHaveLength(0);
    await userEvent.type(screen.getByLabelText(/^Passphrase(?! again)/), ' but long now');
    await userEvent.type(screen.getByLabelText(/Passphrase again/), 'different');
    expect(await screen.findByText('The two passphrases differ.')).toBeInTheDocument();
    await userEvent.click(download);
    expect(api.to('POST /api/o/acme/connections/export')).toHaveLength(0);

    await userEvent.clear(screen.getByLabelText(/Passphrase again/));
    await userEvent.type(screen.getByLabelText(/Passphrase again/), 'short but long now');
    await userEvent.click(download);
    await vi.waitFor(() => expect(onClose).toHaveBeenCalledOnce());
    expect(api.to('POST /api/o/acme/connections/export')[0]?.body).toEqual({ ids: ['c1'], passphrase: 'short but long now', code: '' });
    expect(saved[0]?.name).toBe(`integrations-acme-sales-files-${day()}.json`);
  });

  it('shows why the download failed, and can be cancelled', async () => {
    mockApi({ 'POST /api/o/acme/connections/export': { status: 403, body: { error: 'Only owners and admins can download.' } } });
    const onClose = vi.fn();
    renderPage(<ExportDialog org="acme" count={3} onClose={onClose} />);
    await userEvent.click(screen.getByRole('button', { name: 'Download' }));
    expect(await screen.findByText('Only owners and admins can download.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Download' })).toBeEnabled();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(onClose).toHaveBeenCalledOnce();
  });
});

describe('Upload connections', () => {
  const IMPORT = 'POST /api/o/acme/connections/import';
  const input = () => screen.getByLabelText('Integrations file');
  const planned = { planned: [{ name: 'Mail', provider: 'resend', providerName: 'Resend', action: 'add' }], skipped: [], secrets: 'left-out' };
  /** The first answer is the preview, the next the upload. */
  const uploads = (done: unknown, plan: unknown = planned) =>
    mockApi({ [IMPORT]: ({ body }: { body: unknown }) => ((body as { preview?: boolean }).preview ? plan : done) });
  const pick = (file?: File) => fireEvent.change(input(), { target: { files: file ? [file] : [] } });

  it('refuses a file that is not a download, and ignores no file', async () => {
    mockApi({});
    renderPage(<ImportDialog org="acme" onClose={() => undefined} onDone={() => undefined} />);
    pick(new File(['not json'], 'notes.txt'));
    expect(await screen.findByText('notes.txt is not a downloaded integrations file.')).toBeInTheDocument();
    pick();
    await vi.waitFor(() => expect(screen.queryByText(/is not a downloaded integrations file/)).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    expect(await screen.findByText('Choose a file.')).toBeInTheDocument();
    expect(input()).toHaveAttribute('aria-invalid', 'true');
  });

  it('uploads a file with its passphrase and says what it restored', async () => {
    const api = uploads({ created: 1, updated: 2, skipped: [], secrets: 'restored', connections: [] }, {
      planned: [...planned.planned, { name: 'Bills', provider: 'smtp', providerName: 'SMTP', action: 'replace' }],
      skipped: [],
      secrets: 'passphrase-needed',
    });
    const onDone = vi.fn();
    const onClose = vi.fn();
    renderPage(<ImportDialog org="acme" onClose={onClose} onDone={onDone} />);
    pick(new File(['{"format":"dashapp.integrations"}'], 'backup.json'));
    expect(await screen.findByText('backup.json')).toBeInTheDocument();
    expect(screen.getByText('Will be added (1)')).toBeInTheDocument();
    expect(screen.getByText('Mail (Resend)')).toBeInTheDocument();
    expect(screen.getByText('Will be replaced (1)')).toBeInTheDocument();
    expect(screen.getByText('Bills (SMTP)')).toBeInTheDocument();
    expect(screen.getByText(/This file has keys: enter its passphrase/)).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Passphrase/), 'long passphrase');
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    expect(await screen.findByText(/1 added, 2 updated\. Keys and tokens were restored\./)).toBeInTheDocument();
    expect(screen.getByText(/1 added/).closest('.MuiAlert-root')).toHaveClass('MuiAlert-colorSuccess');
    expect(screen.queryByText('Will be added (1)')).not.toBeInTheDocument();
    expect(api.to(IMPORT).map((r) => r.body)).toEqual([
      { file: { format: 'dashapp.integrations' }, preview: true },
      { file: { format: 'dashapp.integrations' }, passphrase: 'long passphrase', code: '' },
    ]);
    expect(onDone).toHaveBeenCalledOnce();
    await userEvent.click(screen.getByRole('button', { name: 'Done' }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('lists what it skipped, and says when keys were left out', async () => {
    const skipped = [{ name: 'Old SMS', provider: 'kaleyra', reason: 'Unknown provider "kaleyra".' }];
    uploads({ created: 0, updated: 0, skipped, secrets: 'left-out', connections: [] }, { planned: [], skipped, secrets: 'left-out' });
    renderPage(<ImportDialog org="acme" onClose={() => undefined} onDone={() => undefined} />);
    pick(new File(['{}'], 'a.json'));
    await screen.findByText('a.json');
    expect(screen.getByText('Nothing in this file can be uploaded.')).toBeInTheDocument();
    expect(screen.getByText(/Will be skipped/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    expect(await screen.findByText(/0 added, 0 updated, 1 skipped\. The file had no keys/)).toBeInTheDocument();
    expect(screen.getByText('Old SMS: Unknown provider "kaleyra".')).toBeInTheDocument();
    expect(screen.getByText(/0 added/).closest('.MuiAlert-root')).toHaveClass('MuiAlert-colorWarning');
  });

  it('asks for the passphrase again when the keys were not restored', async () => {
    uploads({ created: 1, updated: 0, skipped: [], secrets: 'passphrase-needed', connections: [] });
    renderPage(<ImportDialog org="acme" onClose={() => undefined} onDone={() => undefined} />);
    pick(new File(['{}'], 'a.json'));
    await screen.findByText('a.json');
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    expect(await screen.findByText(/upload again with the passphrase/)).toBeInTheDocument();
  });

  it('shows why the upload failed', async () => {
    const onDone = vi.fn();
    uploads({ status: 409, body: { error: 'Someone else changed the default at the same moment.' } });
    renderPage(<ImportDialog org="acme" onClose={() => undefined} onDone={onDone} />);
    pick(new File(['{}'], 'a.json'));
    await screen.findByText('a.json');
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    expect(await screen.findByText('Someone else changed the default at the same moment.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeInTheDocument();
    expect(onDone).not.toHaveBeenCalled();
  });

  it('says so when the file is JSON of something else', async () => {
    mockApi({ [IMPORT]: { status: 400, body: { error: 'This is not a connections file downloaded from Integrations.' } } });
    renderPage(<ImportDialog org="acme" onClose={() => undefined} onDone={() => undefined} />);
    pick(new File(['{}'], 'a.json'));
    expect(await screen.findByText('This is not a connections file downloaded from Integrations.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Choose a file' })).toBeInTheDocument();
  });
});

describe('Test log', () => {
  const TESTS = 'GET /api/o/acme/tests';
  const entry = (id: string, result: 'passed' | 'failed', message: string): TestEntry => ({
    id,
    createdAt: '2026-12-01T10:00:00Z',
    values: { connection: 'Bunny files', provider: 'bunny-storage', result, message, durationMs: 120, testedBy: 'asha@acme.com' },
  });

  it('lists the tests of one connection and downloads them', async () => {
    const tests = [entry('t1', 'passed', 'Bunny accepted the key.'), entry('t2', 'failed', 'Bunny refused the key.')];
    const api = mockApi({ [TESTS]: { tests } });
    const onClose = vi.fn();
    renderPage(<TestLogDialog org="acme" connection={connection} onClose={onClose} />);
    expect(screen.getByRole('progressbar')).toBeInTheDocument();
    expect(await screen.findByText('Bunny accepted the key.')).toBeInTheDocument();
    expect(screen.getByText('Passed')).toBeInTheDocument();
    expect(screen.getByText('Failed')).toBeInTheDocument();
    expect(screen.getAllByText(/120 ms · asha@acme\.com/)).toHaveLength(2);
    expect(api.to(TESTS)[0]?.query.get('limit')).toBe('50');
    await userEvent.click(screen.getByRole('button', { name: 'Download' }));
    expect(saved[0]?.name).toBe('test-log-c1.json');
    expect(await savedJson()).toEqual(tests);
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('says when there are no tests, with nothing to download', async () => {
    mockApi({ [TESTS]: { tests: [] } });
    renderPage(<TestLogDialog org="acme" connection={connection} onClose={() => undefined} />);
    expect(await screen.findByText('Not tested yet.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Download' })).toBeDisabled();
  });

  it('shows why the log could not load', async () => {
    mockApi({ [TESTS]: { status: 500, body: { error: 'Log unavailable' } } });
    renderPage(<TestLogDialog org="acme" connection={connection} onClose={() => undefined} />);
    expect(await screen.findByText('Log unavailable')).toBeInTheDocument();
  });
});

/** A stand-in for XMLHttpRequest (the file upload reports progress through it) that the test answers by hand. */
class FakeXhr {
  static last: FakeXhr | null = null;
  status = 0;
  responseText = '';
  upload: { onprogress: ((event: { lengthComputable: boolean; loaded: number; total: number }) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onabort: (() => void) | null = null;
  constructor() {
    FakeXhr.last = this;
  }
  open() {}
  setRequestHeader() {}
  send() {}
  abort() {}
  respond(status: number, text: string) {
    this.status = status;
    this.responseText = text;
    this.onload?.();
  }
}

describe('Upload through storage', () => {
  const UPLOAD = 'POST /api/o/acme/connections/c1/upload';
  const choose = () => fireEvent.change(screen.getByLabelText('File to upload'), { target: { files: [new File(['png'], 'logo.png')] } });

  it('uploads a file into a folder and links to it', async () => {
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const api = mockApi({ [UPLOAD]: { ok: true, message: 'Uploaded to Bunny.', url: 'https://cdn.acme.com/dashapp-test/logo.png', path: 'dashapp-test/logo.png' } });
    const onDone = vi.fn();
    renderPage(<UploadDialog org="acme" connection={connection} onClose={() => undefined} onDone={onDone} />);
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    expect(await screen.findByText('Choose a file.')).toBeInTheDocument();
    expect(api.to(UPLOAD)).toHaveLength(0);
    choose();
    expect(screen.getByRole('button', { name: 'logo.png' })).toBeInTheDocument();
    expect(screen.getByLabelText('Folder')).toHaveValue('dashapp-test');
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    expect(screen.getByRole('button', { name: 'Uploading…' })).toBeDisabled();
    act(() => FakeXhr.last!.upload.onprogress!({ lengthComputable: true, loaded: 1, total: 2 }));
    expect(await screen.findByRole('progressbar', { name: 'Upload progress' })).toHaveAttribute('aria-valuenow', '50');
    FakeXhr.last!.respond(201, JSON.stringify({ id: 'f1', name: 'logo.png' }));
    expect(await screen.findByRole('link', { name: 'https://cdn.acme.com/dashapp-test/logo.png' })).toHaveAttribute('href', 'https://cdn.acme.com/dashapp-test/logo.png');
    expect(screen.getByText(/Uploaded to Bunny\./)).toBeInTheDocument();
    expect(api.to(UPLOAD)[0]?.body).toEqual({ fileId: 'f1', folder: 'dashapp-test' });
    expect(onDone).toHaveBeenCalledOnce();
  });

  it("shows the provider's refusal without a link, into the top folder", async () => {
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const api = mockApi({ [UPLOAD]: { ok: false, message: 'Bunny refused the key.', url: null } });
    renderPage(<UploadDialog org="acme" connection={connection} onClose={() => undefined} onDone={() => undefined} />);
    choose();
    await userEvent.clear(screen.getByLabelText('Folder'));
    await userEvent.type(screen.getByLabelText('Folder'), '  ');
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    FakeXhr.last!.respond(201, JSON.stringify({ id: 'f2' }));
    const alert = await screen.findByText(/Bunny refused the key\./);
    expect(alert.closest('.MuiAlert-root')).toHaveClass('MuiAlert-colorError');
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
    expect(api.to(UPLOAD)[0]?.body).toEqual({ fileId: 'f2', folder: '' });
  });

  it('shows why the file could not be stored, and Close closes', async () => {
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    mockApi({});
    const onClose = vi.fn();
    const onDone = vi.fn();
    renderPage(<UploadDialog org="acme" connection={connection} onClose={onClose} onDone={onDone} />);
    choose();
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    FakeXhr.last!.respond(413, '');
    expect(await screen.findByText('This file is too large.')).toBeInTheDocument();
    expect(onDone).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('forgets the file when the choice is cancelled', () => {
    mockApi({});
    renderPage(<UploadDialog org="acme" connection={connection} onClose={() => undefined} onDone={() => undefined} />);
    choose();
    fireEvent.change(screen.getByLabelText('File to upload'), { target: { files: [] } });
    expect(screen.getByRole('button', { name: 'Choose a file' })).toBeInTheDocument();
  });
});

describe('Request an integration', () => {
  const REQUESTS = 'POST /api/o/acme/requests';
  const groups = [
    { id: 'ai', name: 'AI', summary: 'Models.', slots: ['ai'] },
    { id: 'maps', name: 'Maps', summary: 'Maps.', slots: ['maps'] },
  ];

  it('sends the request to the platform team', async () => {
    const api = mockApi({ [REQUESTS]: { id: 'r1' } });
    const onClose = vi.fn();
    renderPage(<RequestDialog org="acme" groups={groups} initialGroup="ai" onClose={onClose} />);
    expect(screen.getByRole('combobox', { name: 'Kind' })).toHaveTextContent('AI');
    await userEvent.type(screen.getByLabelText(/^Integration/), 'Cohere');
    await userEvent.click(screen.getByRole('combobox', { name: 'Kind' }));
    await userEvent.click(screen.getByRole('option', { name: 'Something else' }));
    await userEvent.type(screen.getByLabelText(/Website or API docs/), 'https://docs.cohere.com');
    await userEvent.type(screen.getByLabelText(/What should it do/), 'Embeddings for search.');
    await userEvent.click(screen.getByRole('button', { name: 'Send request' }));
    expect(await screen.findByText('Sent to the dashapp team. Follow it, and their answer, under Requests.')).toBeInTheDocument();
    expect(api.to(REQUESTS)[0]?.body).toEqual({ title: 'Cohere', group: 'other', website: 'https://docs.cohere.com', details: 'Embeddings for search.' });
    expect(screen.queryByRole('button', { name: 'Send request' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("shows the server's field problems", async () => {
    mockApi({ [REQUESTS]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { title: 'We are adding that one.', website: 'Use an https:// address.' } } } });
    renderPage(<RequestDialog org="acme" groups={groups} initialGroup="maps" onClose={() => undefined} />);
    await userEvent.click(screen.getByRole('button', { name: 'Send request' }));
    expect(await screen.findByText('Name the integration.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/^Integration/), 'x');
    await userEvent.click(screen.getByRole('button', { name: 'Send request' }));
    expect(await screen.findByText('Check the highlighted fields.')).toBeInTheDocument();
    expect(screen.getByText('We are adding that one.')).toBeInTheDocument();
    expect(screen.getByText('Use an https:// address.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeInTheDocument();
  });

  it('shows a network failure', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => Promise.reject(new Error('Network down'))));
    renderPage(<RequestDialog org="acme" groups={groups} initialGroup="maps" onClose={() => undefined} />);
    await userEvent.type(screen.getByLabelText(/^Integration/), 'x');
    await userEvent.click(screen.getByRole('button', { name: 'Send request' }));
    expect(await screen.findByText('Network down')).toBeInTheDocument();
  });
});

describe('Codes before keys leave or arrive', () => {
  const needed = { status: 403, body: { error: 'Ask for a code: it is sent to your email address.', stepUp: true } };
  const CODE = 'POST /api/o/acme/managers/code';

  it('asks for the emailed code when a download with keys needs one, and sends it', async () => {
    const EXPORT = 'POST /api/o/acme/connections/export';
    const api = mockApi({ [EXPORT]: ({ body }: { body: unknown }) => ((body as { code: string }).code === '123456' ? { format: 'x' } : needed), [CODE]: { sentTo: 'o•••@acme.example', minutes: 10 } });
    const onClose = vi.fn();
    renderPage(<ExportDialog org="acme" count={3} onClose={onClose} />);
    await userEvent.click(screen.getByRole('switch', { name: 'Include keys and tokens' }));
    await userEvent.type(screen.getByLabelText(/^Passphrase(?! again)/), 'long enough passphrase');
    await userEvent.type(screen.getByLabelText(/^Passphrase again/), 'long enough passphrase');
    await userEvent.click(screen.getByRole('button', { name: 'Download' }));
    expect(await screen.findByText(/Your organization asks for a code/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Email me a code' }));
    expect(await screen.findByText(/A code was sent to o•••@acme.example/)).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Code from your email'), '123456');
    await userEvent.click(screen.getByRole('button', { name: 'Download' }));
    await vi.waitFor(() => expect(onClose).toHaveBeenCalledOnce());
    expect(api.to(EXPORT)[1]?.body).toMatchObject({ code: '123456' });
  });

  it('asks for the emailed code when an upload with keys needs one', async () => {
    const IMPORT = 'POST /api/o/acme/connections/import';
    mockApi({
      [IMPORT]: ({ body }: { body: { preview?: boolean; code?: string } }) =>
        body.preview ? { planned: [], skipped: [], secrets: 'passphrase-needed' } : body.code === '654321' ? { created: 1, updated: 0, skipped: [], secrets: 'restored', connections: [] } : needed,
      [CODE]: { status: 400, body: { error: 'Connect an email provider first: the code is sent by email.' } },
    });
    renderPage(<ImportDialog org="acme" onClose={() => undefined} onDone={() => undefined} />);
    fireEvent.change(screen.getByLabelText('Integrations file'), { target: { files: [new File(['{}'], 'a.json')] } });
    await screen.findByText('a.json');
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Email me a code' }));
    expect(await screen.findByText('Connect an email provider first: the code is sent by email.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Code from your email'), '654321');
    await userEvent.click(screen.getByRole('button', { name: 'Upload' }));
    expect(await screen.findByText(/1 added/)).toBeInTheDocument();
  });
});
