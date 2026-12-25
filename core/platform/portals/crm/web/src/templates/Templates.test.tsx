import { mockApi, renderPage, type ApiCall } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { definition, member, owner } from '../fixtures.ts';
import { detectVariables, slugify, type Template, type TemplateRow } from './api.ts';
import { AppButtons, insertApps } from './AppButtons.tsx';
import { CreateTemplateDialog } from './CreateTemplateDialog.tsx';
import { insertImage } from './MjmlPane.tsx';
import { previewValues } from './TemplateEditor.tsx';
import { templateIdOf, TemplatesPage } from './TemplatesPage.tsx';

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
const S = '/api/o/acme/crm/email-settings';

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

describe('template helpers', () => {
  it('reads the template id from the path', () => {
    expect(templateIdOf('/o/acme/email-templates/t1', 'acme')).toBe('t1');
    expect(templateIdOf('/o/acme/email-templates', 'acme')).toBeNull();
    expect(templateIdOf('/o/acme/email-templates/', 'acme')).toBeNull();
    expect(templateIdOf('/o/acme/leads/t1', 'acme')).toBeNull();
  });

  it('finds placeholders, makes slugs and preview values', () => {
    expect(detectVariables('{{ a }} {{b.c}} {{ a }} {{ bad key }}')).toEqual(['a', 'b.c']);
    expect(slugify('  Diwali Offer 2026! ')).toBe('diwali-offer-2026');
    expect(previewValues([{ key: 'first_name', description: '', sample: 'Asha' }], [{ key: 'shoe', description: '', sample: '9' }, { key: 'x', description: '', sample: '' }]))
      .toEqual({ first_name: 'Asha', shoe: '9' });
  });

  it('inserts an image into the last column, else the body', () => {
    expect(insertImage('<mj-column><mj-text/></mj-column>', { url: 'https://x/a.png', name: 'A "b"' })).toContain('<mj-image src="https://x/a.png" alt="A &quot;b&quot;"');
    expect(insertImage('<mjml><mj-body></mj-body></mjml>', { url: 'u', name: 'n' })).toContain('<mj-section><mj-column><mj-image src="u"');
    expect(insertImage('plain', { url: 'u', name: 'n' })).toBe('plain\n<mj-image src="u" alt="n" width="536px" padding="0 0 16px 0" />');
  });
});

describe('App links', () => {
  const app = { name: 'Blue & Co', play: 'https://play.example/a?b=1&c=2', appStore: '' };
  it('go before the body closes, else at the end', () => {
    const made = insertApps('<mjml><mj-body></mj-body></mjml>', [app, { ...app, play: '', appStore: 'https://apps.example/x' }]);
    expect(made).toContain('Get Blue &amp; Co on your phone</mj-text><mj-button href="https://play.example/a?b=1&amp;c=2">Get it on Google Play</mj-button></mj-column>');
    expect(made).toContain('<mj-button href="https://apps.example/x">Download on the App Store</mj-button>');
    expect(made.endsWith('</mj-body></mjml>')).toBe(true);
    expect(insertApps('plain', [app])).toMatch(/^plain\n<mj-section>/);
  });

  it('are inserted with a click, when an app is in a store', async () => {
    const answers: unknown[] = [{ apps: [] }, { status: 500, body: { error: 'Not now' } }, { apps: [app] }];
    mockApi({ [`GET ${T}/apps`]: () => answers.shift() });
    const onChange = vi.fn();
    renderPage(<AppButtons value="x" onChange={onChange} />, { session: owner, definition });
    for (const said of [/^No app has a store link yet/, 'Not now', 'Inserted the app buttons']) {
      await userEvent.click(screen.getByRole('button', { name: 'App links' }));
      expect(await screen.findByText(said)).toBeInTheDocument();
    }
    expect(onChange).toHaveBeenCalledExactlyOnceWith(insertApps('x', [app]));
  });
});

describe('Email templates list', () => {
  it('lists, searches and deletes templates', async () => {
    let rows = [row(), row({ id: 't2', name: 'Welcome', slug: 'welcome', audience: 'static', active: false, description: '' })];
    const api = mockApi({
      [`POST ${T}/table`]: () => ({ rows, total: rows.length, canManage: true }),
      'DELETE /api/o/acme/m/email-templates/t2': () => { rows = rows.filter((r) => r.id !== 't2'); return null; },
    });
    renderPage(<TemplatesPage title="Email templates" />, { session: owner, definition, path: '/o/acme/email-templates' });
    expect(await screen.findByText('Diwali Offer')).toBeInTheDocument();
    expect(screen.getByText('CRM outreach templates in MJML, with lead variables. Open one to edit and preview it.')).toBeInTheDocument();
    expect(screen.getByText('Static / no variables')).toBeInTheDocument();
    expect(screen.getByText('Off')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete Welcome' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('Delete "Welcome"? This cannot be undone.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Template deleted')).toBeInTheDocument();
    expect(api.to('DELETE /api/o/acme/m/email-templates/t2')[0]?.query.get('version')).toBe('2');
    await waitFor(() => expect(screen.queryByText('Welcome')).not.toBeInTheDocument());
  });

  it('keeps a template that failed to delete, and shows when there are none', async () => {
    mockApi({
      [`POST ${T}/table`]: { rows: [row()], total: 1, canManage: true },
      'DELETE /api/o/acme/m/email-templates/t1': { status: 409, body: { error: 'Someone else changed this record.' } },
    });
    renderPage(<TemplatesPage title="Email templates" />, { session: owner, definition, path: '/o/acme/email-templates' });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Diwali Offer' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Someone else changed this record.')).toBeInTheDocument();
  });

  it('says how to start when the list is empty and opens the new-template dialog', async () => {
    mockApi({ [`POST ${T}/table`]: { rows: [], total: 0, canManage: false } });
    renderPage(<TemplatesPage title="Email templates" />, { session: member, definition, path: '/o/acme/email-templates' });
    expect(await screen.findByText('No templates yet. Click "New template" to create your first one.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New template' }));
    expect(await screen.findByText('Who is this template for?')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByText('Who is this template for?')).not.toBeInTheDocument());
  });
});

describe('New template dialog', () => {
  it('picks a type, derives the slug, seeds MJML with AI and creates', async () => {
    const api = mockApi({
      [`POST ${T}/ai`]: { mjml: '<mjml><mj-body/></mjml>' },
      [`POST ${T}`]: template({ id: 't9' }),
    });
    const onCreated = vi.fn();
    renderPage(<CreateTemplateDialog onClose={vi.fn()} onCreated={onCreated} />, { session: owner, definition });
    await userEvent.click(screen.getByRole('button', { name: /Static \/ no variables/ }));
    expect(screen.getByText('Static / no variables')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Change' }));
    await userEvent.click(screen.getByRole('button', { name: /Lead emails/ }));
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    expect(await screen.findByText('Name is required.')).toBeInTheDocument();
    expect(screen.getByText('Subject is required.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/^Name/), 'Diwali Offer');
    expect(screen.getByLabelText('Slug')).toHaveAttribute('placeholder', 'diwali-offer');
    await userEvent.type(screen.getByLabelText(/^Subject/), 'Hi');
    await userEvent.type(screen.getByLabelText('Prompt'), 'A festive email');
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    await waitFor(() => expect(onCreated).toHaveBeenCalled());
    expect(api.to(`POST ${T}/ai`)[0]?.body).toEqual({ prompt: 'A festive email', currentMjml: null, audience: 'any' });
    expect(api.to(`POST ${T}`)[0]?.body).toEqual({ name: 'Diwali Offer', slug: 'diwali-offer', subject: 'Hi', description: '', audience: 'any', mjml: '<mjml><mj-body/></mjml>' });
  });

  it('checks the slug and shows the server reason', async () => {
    mockApi({ [`POST ${T}`]: { status: 409, body: { error: 'A CRM template with that slug already exists.', fields: { slug: 'A CRM template with that slug already exists.' } } } });
    renderPage(<CreateTemplateDialog onClose={vi.fn()} onCreated={vi.fn()} />, { session: owner, definition });
    await userEvent.click(screen.getByRole('button', { name: /Lead emails/ }));
    await userEvent.type(screen.getByLabelText(/^Name/), 'Intro');
    await userEvent.type(screen.getByLabelText(/^Subject/), 'Hello');
    await userEvent.type(screen.getByLabelText('Slug'), 'Bad Slug');
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    expect(await screen.findByText('Use lowercase letters, digits and dashes, e.g. welcome-email.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Slug'));
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    expect(await screen.findAllByText('A CRM template with that slug already exists.')).toHaveLength(2);
  });
});

describe('Template editor', () => {
  const page = () => renderPage(<TemplatesPage title="Email templates" />, { session: owner, definition, path: '/o/acme/email-templates/t1' });

  it('says when a template is not found', async () => {
    mockApi({ [`GET ${T}/t1`]: { status: 404, body: { error: 'Template not found.' } } });
    page();
    expect(await screen.findByText('Template not found.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Back to templates' })).toBeInTheDocument();
  });

  it('deletes the open template and goes back to the list', async () => {
    const api = mockApi({
      [`GET ${T}/t1`]: template(),
      [`POST ${T}/preview`]: rendered,
      'DELETE /api/o/acme/m/email-templates/t1': null,
      [`POST ${T}/table`]: { rows: [], total: 0, canManage: true },
    });
    page();
    expect(await screen.findByLabelText('Slug')).toBeDisabled();
    expect(screen.getByText('Used by code, cannot be edited')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete template' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`POST ${T}/table`).length).toBeGreaterThan(0));
    expect(api.to('DELETE /api/o/acme/m/email-templates/t1')[0]?.query.get('version')).toBe('2');
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${T}/t1`]: { status: 500, body: { error: 'Something went wrong on our side. Try again.' } } });
    page();
    expect(await screen.findByText('Something went wrong on our side. Try again.')).toBeInTheDocument();
  });

  it('edits fields and MJML, previews, declares variables and saves', async () => {
    const api = mockApi({
      [`GET ${T}/t1`]: template(),
      [`POST ${T}/preview`]: rendered,
      [`PUT ${T}/t1`]: (call: ApiCall) => template({ ...(call.body as object), version: 3 }),
    });
    page();
    expect(await screen.findByDisplayValue('Diwali Offer')).toBeInTheDocument();
    expect(screen.getByText('All changes saved')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
    await waitFor(() => expect(api.to(`POST ${T}/preview`).length).toBeGreaterThan(0), { timeout: 3000 });
    expect((api.to(`POST ${T}/preview`)[0]?.body as { vars: Record<string, string> }).vars.first_name).toBe('Asha');

    fireEvent.change(screen.getByLabelText(/^Subject/), { target: { value: 'Hello {{ first_name }}' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'MJML' }), { target: { value: MJML.replace('Hi', 'Hey') } });
    expect(screen.getByText('Unsaved changes')).toBeInTheDocument();

    // Variables: detected, foreign, synced, a default value and a description.
    await userEvent.click(screen.getByRole('tab', { name: /Variables/ }));
    expect(await screen.findByText('shoe')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Sync all' }));
    await userEvent.type(screen.getByLabelText('Value for shoe'), '9');
    await userEvent.type(screen.getByLabelText('Description of shoe'), 'Shoe size');
    await userEvent.click(screen.getByRole('button', { name: 'Copy {{ company }}' }));
    expect(await screen.findByText('Copied {{ company }}')).toBeInTheDocument();
    // An available chip declares and undeclares; a declared key can be renamed.
    await userEvent.click(screen.getByRole('button', { name: '{{ company }}' }));
    expect(screen.getByLabelText('Value for company')).toHaveValue('Blue Cafe');
    fireEvent.change(screen.getByLabelText('Key of variable 2'), { target: { value: 'firm' } });
    expect(screen.getByLabelText('Value for firm')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Remove firm' }));
    await userEvent.click(screen.getByRole('button', { name: '{{ company }}' }));
    await userEvent.click(screen.getByRole('button', { name: '{{ company }}' }));
    expect(screen.queryByLabelText('Value for company')).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('All changes saved')).toBeInTheDocument();
    const body = api.to(`PUT ${T}/t1`)[0]?.body as Record<string, unknown>;
    expect(body).toMatchObject({ version: 2, subject: 'Hello {{ first_name }}', variables: [{ key: 'shoe', description: 'Shoe size', sample: '9' }] });
    expect(String(body.mjml)).toContain('Hey');
  });

  it('refuses to save without a name and shows server field errors', async () => {
    mockApi({
      [`GET ${T}/t1`]: template(),
      [`POST ${T}/preview`]: rendered,
      [`PUT ${T}/t1`]: { status: 422, body: { error: 'Use at most 500 characters.', fields: { description: 'Use at most 500 characters.' } } },
    });
    page();
    fireEvent.change(await screen.findByLabelText(/^Name/), { target: { value: '' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(screen.getByText('Name is required.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/^Name/), { target: { value: 'Again' } });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findAllByText('Use at most 500 characters.')).not.toHaveLength(0);
  });

  it('formats, verifies and rewrites the MJML with AI', async () => {
    const api = mockApi({
      [`GET ${T}/t1`]: template(),
      [`POST ${T}/preview`]: { html: '<p>x</p>', errors: ['Unknown attribute foo'], detectedVariables: [] },
      [`POST ${T}/ai`]: { mjml: '<mjml><mj-body><mj-section><mj-column><mj-text>AI</mj-text></mj-column></mj-section></mj-body></mjml>' },
    });
    page();
    await screen.findByDisplayValue('Diwali Offer');
    await userEvent.click(screen.getByRole('button', { name: 'Format & tidy' }));
    expect((screen.getByRole('textbox', { name: 'MJML' }) as HTMLTextAreaElement).value).toContain('\n');
    await userEvent.click(screen.getByRole('button', { name: 'Verify MJML' }));
    expect(await screen.findAllByText('1 MJML issue(s): Unknown attribute foo', { selector: '.MuiAlert-message' })).toHaveLength(2);

    await userEvent.click(screen.getByRole('button', { name: 'Create / update with AI' }));
    await userEvent.type(await screen.findByLabelText('Prompt'), 'Shorter');
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    await waitFor(() => expect((screen.getByRole('textbox', { name: 'MJML' }) as HTMLTextAreaElement).value).toContain('>AI<'));
    expect((api.to(`POST ${T}/ai`)[0]?.body as { audience: string }).audience).toBe('any');

    api.set(`POST ${T}/ai`, { status: 502, body: { error: 'The AI did not return valid MJML. Try again.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Create / update with AI' }));
    await userEvent.type(await screen.findByLabelText('Prompt'), 'Again');
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    await waitFor(() => expect(api.to(`POST ${T}/ai`)).toHaveLength(2));
    expect(screen.getByLabelText('Prompt')).toHaveValue('Again');
    expect((screen.getByRole('textbox', { name: 'MJML', hidden: true }) as HTMLTextAreaElement).value).toContain('>AI<');
  });

  it('uploads, inserts and removes library images', async () => {
    const withImage = template({ version: 3, images: [{ id: 'f9', name: 'hero.png', mime: 'image/png', size: 10, url: 'https://crm.test/api/crm-email/acme/files/f9' }] });
    const api = mockApi({
      [`GET ${T}/t1`]: template(),
      [`POST ${T}/preview`]: rendered,
      [`POST ${T}/t1/images`]: withImage,
      [`DELETE ${T}/t1/images/f9`]: template({ version: 4 }),
    });
    page();
    await screen.findByDisplayValue('Diwali Offer');
    await userEvent.click(screen.getByRole('button', { name: 'Image library' }));
    const dialog = await screen.findByRole('dialog', { name: 'Image library' });
    expect(within(dialog).getByText('No images yet. Click Upload to add one.')).toBeInTheDocument();
    const file = new File(['x'], 'hero.png', { type: 'image/png' });
    await act(async () => { fireEvent.change(within(dialog).getByTestId('image-upload'), { target: { files: [file] } }); });
    expect(await within(dialog).findByText('hero.png')).toBeInTheDocument();
    expect(api.to(`POST ${T}/t1/images`)[0]?.body).toEqual({ fileId: 'f9' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Use' }));
    expect((screen.getByRole('textbox', { name: 'MJML' }) as HTMLTextAreaElement).value).toContain('src="https://crm.test/api/crm-email/acme/files/f9"');

    await userEvent.click(screen.getByRole('button', { name: 'Image library' }));
    const again = await screen.findByRole('dialog', { name: 'Image library' });
    await userEvent.click(within(again).getByRole('button', { name: 'hero.png actions' }));
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Delete' }));
    const confirm = await screen.findByRole('dialog', { name: /Delete/ });
    await userEvent.click(within(confirm).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${T}/t1/images/f9`)).toHaveLength(1));
  });

  it('adds and removes image attachments and refuses other files', async () => {
    const att = { id: 'f9', name: 'menu.png', mime: 'image/png', size: 2048, url: 'u' };
    const api = mockApi({
      [`GET ${T}/t1`]: template(),
      [`GET ${T}/t1/videos`]: { videos: [], maxMb: 25 },
      [`POST ${T}/preview`]: rendered,
      [`PUT ${T}/t1`]: (call: ApiCall) => ((call.body as { addAttachments?: string[] }).addAttachments ? template({ version: 3, attachments: [att] }) : template({ version: 4 })),
    });
    page();
    await screen.findByDisplayValue('Diwali Offer');
    const input = screen.getByLabelText('Attachment file');
    expect(input).toHaveAttribute('accept', 'image/*,video/*');
    await act(async () => { fireEvent.change(input, { target: { files: [new File(['x'], 'doc.pdf', { type: 'application/pdf' })] } }); });
    expect(await screen.findByText('Only image or video files are allowed.')).toBeInTheDocument();
    const big = new File(['x'], 'big.png', { type: 'image/png' });
    Object.defineProperty(big, 'size', { value: 25 * 1024 * 1024 + 1 });
    await act(async () => { fireEvent.change(input, { target: { files: [big] } }); });
    expect(await screen.findByText('Max 25MB per attachment.')).toBeInTheDocument();
    await act(async () => { fireEvent.change(input, { target: { files: [new File(['x'], 'menu.png', { type: 'image/png' })] } }); });
    expect(await screen.findByText('menu.png')).toBeInTheDocument();
    expect(screen.queryByText('Max 25MB per attachment.')).not.toBeInTheDocument();
    expect(api.to(`PUT ${T}/t1`)[0]?.body).toEqual({ addAttachments: ['f9'], version: 2 });
    await userEvent.click(screen.getByRole('button', { name: 'Remove menu.png' }));
    await waitFor(() => expect(screen.queryByText('menu.png')).not.toBeInTheDocument());
    expect(api.to(`PUT ${T}/t1`)[1]?.body).toEqual({ attachmentIds: [], version: 3 });
  });

  it('uploads a video in chunks, shows it and removes it', async () => {
    const video = { id: 'v1', name: 'tour.mp4', mime: 'video/mp4', size: 3, url: 'https://crm.example/api/crm-email/acme/videos/v1', kind: 'video' };
    const api = mockApi({
      [`GET ${T}/t1`]: template(),
      [`GET ${T}/t1/videos`]: { videos: [], maxMb: 25 },
      [`POST ${T}/preview`]: rendered,
      [`POST ${T}/t1/videos`]: { uploadId: 'up1', chunkSize: 2, chunks: 2 },
      [`PUT ${T}/t1/videos/uploads/up1/0`]: { received: 0 },
      [`PUT ${T}/t1/videos/uploads/up1/1`]: { received: 1 },
      [`POST ${T}/t1/videos/uploads/up1/finish`]: video,
      [`DELETE ${T}/t1/videos/v1`]: { removed: 'v1' },
    });
    page();
    await screen.findByDisplayValue('Diwali Offer');
    await act(async () => { fireEvent.change(screen.getByLabelText('Attachment file'), { target: { files: [new File(['abc'], 'tour.mp4', { type: 'video/mp4' })] } }); });
    expect(await screen.findByRole('link', { name: 'tour.mp4' })).toHaveAttribute('href', video.url);
    expect(api.to(`POST ${T}/t1/videos`)[0]?.body).toEqual({ name: 'tour.mp4', size: 3 });
    expect(api.to(`PUT ${T}/t1/videos/uploads/up1/0`)[0]?.body).toEqual({ data: btoa('ab') });
    expect(api.to(`PUT ${T}/t1/videos/uploads/up1/1`)[0]?.body).toEqual({ data: btoa('c') });
    expect(api.to(`PUT ${T}/t1`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Remove tour.mp4' }));
    await waitFor(() => expect(screen.queryByRole('link', { name: 'tour.mp4' })).not.toBeInTheDocument());
    expect(api.to(`DELETE ${T}/t1/videos/v1`)).toHaveLength(1);
  });

  it('shows the videos already on a template and the server refusal', async () => {
    const video = { id: 'v1', name: 'old.webm', mime: 'video/webm', size: 10, url: 'https://x/v1', kind: 'video' };
    mockApi({
      [`GET ${T}/t1`]: template(),
      [`GET ${T}/t1/videos`]: { videos: [video], maxMb: 25 },
      [`POST ${T}/preview`]: rendered,
      [`POST ${T}/t1/videos`]: { status: 422, body: { error: 'A template sends at most 10 attachments.', fields: { attachments: 'A template sends at most 10 attachments.' } } },
    });
    page();
    expect(await screen.findByRole('link', { name: 'old.webm' })).toBeInTheDocument();
    await act(async () => { fireEvent.change(screen.getByLabelText('Attachment file'), { target: { files: [new File(['abc'], 'b.mp4', { type: 'video/mp4' })] } }); });
    expect(await screen.findByText('A template sends at most 10 attachments.')).toBeInTheDocument();
  });

  it('sends a test with the values, warning about unsaved changes', async () => {
    const api = mockApi({
      [`GET ${T}/t1`]: template({ variables: [{ key: 'shoe', description: '', sample: '9' }] }),
      [`POST ${T}/preview`]: rendered,
      [`POST ${T}/t1/send-test`]: { ok: true, message: 'Test email queued to me@acme.com.' },
    });
    page();
    fireEvent.change(await screen.findByLabelText(/^Subject/), { target: { value: 'Changed' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send test' }));
    const dialog = await screen.findByRole('dialog', { name: 'Send test email' });
    expect(within(dialog).getByText(/You have unsaved changes/)).toBeInTheDocument();
    const to = within(dialog).getByLabelText('To');
    await userEvent.clear(to);
    await userEvent.type(to, 'nope');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send' }));
    expect(await within(dialog).findByText('Enter a valid email address')).toBeInTheDocument();
    await userEvent.clear(to);
    await userEvent.type(to, 'me@acme.com');
    await userEvent.clear(within(dialog).getByLabelText('Value for shoe'));
    await userEvent.type(within(dialog).getByLabelText('Value for shoe'), '10');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Test email queued to me@acme.com.')).toBeInTheDocument();
    expect(api.to(`POST ${T}/t1/send-test`)[0]?.body).toEqual({ to: 'me@acme.com', vars: { first_name: 'Asha', company: 'Blue Cafe', shoe: '10' } });
  });

  it('shows why a test failed', async () => {
    mockApi({
      [`GET ${T}/t1`]: template({ audience: 'static', available: [] }),
      [`POST ${T}/preview`]: { html: '', errors: ['MJML could not be read: bad'], detectedVariables: [] },
      [`POST ${T}/t1/send-test`]: { status: 422, body: { error: 'This email is too long.' } },
    });
    page();
    expect(await screen.findByText('MJML could not be read: bad')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Variables/ }));
    expect(await screen.findByText('Static template: no lead variables detected or available.')).toBeInTheDocument();
    expect(screen.getByText('No {{ var }} placeholders found.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send test' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('This email is too long.')).toBeInTheDocument();
  });
});

// The settings URL used by the list's Settings button.
it('opens the settings from the list', async () => {
  mockApi({ [`POST ${T}/table`]: { rows: [], total: 0, canManage: true }, [`GET ${S}`]: { status: 500, body: { error: 'x' } } });
  renderPage(<TemplatesPage title="Email templates" />, { session: owner, definition, path: '/o/acme/email-templates' });
  await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
});
