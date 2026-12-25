import { uploadFile } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { definition, owner } from '../../fixtures.ts';
import type { Asset, EmailSettingsView, ThemeValues } from '../api.ts';
import { BrandAssets } from './BrandAssets.tsx';
import { BrandAssetGroup, SHELVES } from './BrandAssetGroup.tsx';

vi.setConfig({ testTimeout: 30_000 });

// Uploads skip XMLHttpRequest in jsdom.
vi.mock('@dashapp/platform-ui', async (importOriginal) => {
  const real = await importOriginal<typeof import('@dashapp/platform-ui')>();
  return { ...real, uploadFile: vi.fn(async (_org: string, file: File) => ({ id: `f-${file.name}`, name: file.name, mime: file.type, size: file.size })) };
});

const S = '/api/o/acme/crm/email-settings';

const asset = (over: Partial<Asset> = {}): Asset => ({
  id: 'a1', version: 1, kind: 'logo', name: 'Main logo', url: 'https://cdn.example/logo.png', fileId: null, mime: 'image/png', size: 1200, width: 300,
  height: 80, isEmailLogo: false, createdAt: '2026-10-01T10:00:00Z', createdBy: 'owner@acme.com', ...over,
});

const view = (over: Partial<EmailSettingsView> = {}): EmailSettingsView => ({
  theme: {} as ThemeValues, defaults: {} as ThemeValues, isDefaultTheme: true, assets: [asset()], emailLogo: null, orgLogoUrl: null, maxAssets: 100,
  fonts: [], ranges: [], canManage: true, updatedBy: null, updatedAt: null, ...over,
} as EmailSettingsView);

const png = (name: string) => new File(['png'], name, { type: 'image/png' });

function library(v: EmailSettingsView) {
  const reload = vi.fn(async () => {});
  renderPage(<BrandAssets view={v} onChange={vi.fn()} reload={reload} />, { session: owner, definition });
  return reload;
}

const menu = async (name: string, item: string) => {
  await userEvent.click(screen.getByRole('button', { name: `Actions for ${name}` }));
  await userEvent.click(await screen.findByRole('menuitem', { name: item }));
};

/** Without object URLs the pixel size is skipped (jsdom loads no images, so it would wait 3 s). */
function noObjectUrls() {
  const saved = Object.getOwnPropertyDescriptor(URL, 'createObjectURL');
  Object.defineProperty(URL, 'createObjectURL', { value: undefined, configurable: true, writable: true });
  onTestFinished(() => { if (saved) Object.defineProperty(URL, 'createObjectURL', saved); });
}

/**
 * jsdom decodes no images: object URLs name the file, and a stand-in Image loads, fails or never answers by that name.
 * The 3 s "give up on the size" timer runs at once.
 */
function fakeImages() {
  const saved = { create: Object.getOwnPropertyDescriptor(URL, 'createObjectURL'), revoke: Object.getOwnPropertyDescriptor(URL, 'revokeObjectURL') };
  const revoked: string[] = [];
  Object.defineProperty(URL, 'createObjectURL', { value: (f: File) => `blob:${f.name}`, configurable: true, writable: true });
  Object.defineProperty(URL, 'revokeObjectURL', { value: (u: string) => revoked.push(u), configurable: true, writable: true });
  class FakeImage {
    naturalWidth = 0;
    naturalHeight = 0;
    onload: (() => void) | null = null;
    onerror: (() => void) | null = null;
    set src(url: string) {
      queueMicrotask(() => {
        if (url === 'blob:wide.png') { this.naturalWidth = 600; this.naturalHeight = 200; this.onload?.(); }
        if (url === 'flat.png' || url === 'blob:flat.png') this.onload?.();
        if (url === 'blob:thin.png') { this.naturalWidth = 10; this.onload?.(); }
        if (url === 'blob:broken.png') { this.onerror?.(); this.onload?.(); }
      });
    }
  }
  vi.stubGlobal('Image', FakeImage);
  const realTimeout = globalThis.setTimeout;
  vi.stubGlobal('setTimeout', ((fn: () => void, ms?: number, ...rest: unknown[]) => realTimeout(fn, ms === 3000 ? 0 : ms, ...rest)) as typeof setTimeout);
  onTestFinished(() => {
    vi.unstubAllGlobals();
    for (const [key, d] of [['createObjectURL', saved.create], ['revokeObjectURL', saved.revoke]] as const) {
      if (d) Object.defineProperty(URL, key, d);
      else delete (URL as unknown as Record<string, unknown>)[key];
    }
  });
  return revoked;
}

describe('Logos & Images, every path', () => {
  it('reads each image size it can, in time or not, and uploads them', async () => {
    const api = mockApi({ [`POST ${S}/assets`]: { added: [] } });
    const revoked = fakeImages();
    const reload = library(view());
    const files = ['wide.png', 'flat.png', 'thin.png', 'broken.png', 'slow.png'].map(png);
    fireEvent.change(screen.getByTestId('brand-upload-image'), { target: { files } });
    await waitFor(() => expect(api.to(`POST ${S}/assets`)).toHaveLength(1));
    expect(api.to(`POST ${S}/assets`)[0]?.body).toEqual({ items: [
      { kind: 'image', fileId: 'f-wide.png', name: 'wide', width: 600, height: 200 },
      { kind: 'image', fileId: 'f-flat.png', name: 'flat' },
      { kind: 'image', fileId: 'f-thin.png', name: 'thin' },
      { kind: 'image', fileId: 'f-broken.png', name: 'broken' },
      { kind: 'image', fileId: 'f-slow.png', name: 'slow' },
    ] });
    expect(revoked).toEqual(['blob:wide.png', 'blob:flat.png', 'blob:thin.png', 'blob:broken.png', 'blob:slow.png']);
    await waitFor(() => expect(reload).toHaveBeenCalled());
  });

  it('uploads only what fits, lists failed uploads, and closes the warning', async () => {
    const api = mockApi({ [`POST ${S}/assets`]: { added: [] } });
    noObjectUrls();
    library(view({ maxAssets: 3, assets: [asset()] }));
    vi.mocked(uploadFile).mockRejectedValueOnce('offline');
    fireEvent.change(screen.getByTestId('brand-upload-banner'), { target: { files: [png('a.png'), png('b.png'), png('c.png')] } });
    expect(await screen.findByText('a.png: Uploading failed')).toBeInTheDocument();
    expect(screen.getByText('Only 2 more images fit in the library (limit 3).')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`POST ${S}/assets`)).toHaveLength(1));
    expect(api.to(`POST ${S}/assets`)[0]?.body).toEqual({ items: [{ kind: 'banner', fileId: 'f-b.png', name: 'b' }] });
    fireEvent.click(within(screen.getByText('a.png: Uploading failed').closest('[role="alert"]') as HTMLElement).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByText('a.png: Uploading failed')).not.toBeInTheDocument());
  });

  it('says one more image fits, and sends nothing when no file could be uploaded', async () => {
    const api = mockApi({});
    noObjectUrls();
    library(view({ maxAssets: 2, assets: [asset()] }));
    vi.mocked(uploadFile).mockRejectedValueOnce(new Error('The file store is full.'));
    fireEvent.change(screen.getByTestId('brand-upload-logo'), { target: { files: [png('a.png'), png('b.png')] } });
    expect(await screen.findByText('a.png: The file store is full.')).toBeInTheDocument();
    expect(screen.getByText('Only 1 more image fit in the library (limit 2).')).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });

  it('is full: the upload buttons are off and a file picked anyway is refused', async () => {
    const api = mockApi({});
    vi.mocked(uploadFile).mockClear();
    noObjectUrls();
    library(view({ maxAssets: 1 }));
    expect(screen.getByText('The library is full (1 images). Delete one to upload more.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Upload images' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Add' })).toBeDisabled();
    fireEvent.change(screen.getByTestId('brand-upload-image'), { target: { files: [png('a.png')] } });
    expect(await screen.findByText('Only 0 more images fit in the library (limit 1).')).toBeInTheDocument();
    expect(uploadFile).not.toHaveBeenCalled();
    expect(api.calls).toHaveLength(0);
  });

  it('previews an untitled image without a meta line, and closes it both ways', async () => {
    mockApi({});
    library(view({ assets: [asset({ name: '', mime: null, size: null, width: null, height: null })] }));
    await menu('Untitled image', 'Preview');
    let dialog = await screen.findByRole('dialog', { name: 'Untitled image' });
    expect(dialog.querySelector('img')).toHaveAttribute('src', 'https://cdn.example/logo.png');
    expect(dialog.querySelector('p')).toBeNull();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close preview' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    fireEvent.click(await screen.findByRole('button', { name: 'Preview Untitled image' }));
    dialog = await screen.findByRole('dialog', { name: 'Untitled image' });
    fireEvent.keyDown(dialog, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows the meta line in the preview', async () => {
    mockApi({});
    library(view());
    fireEvent.click(screen.getByRole('button', { name: 'Preview Main logo' }));
    const dialog = await screen.findByRole('dialog', { name: 'Main logo' });
    expect(within(dialog).getByText('PNG · 300×80 · 1.2 KB')).toBeInTheDocument();
  });

  it('keeps an untitled image when the delete is cancelled', async () => {
    const api = mockApi({});
    library(view({ assets: [asset({ name: '' })] }));
    await menu('Untitled image', 'Delete');
    const confirm = await screen.findByRole('dialog', { name: 'Delete Untitled image?' });
    expect(confirm).toHaveTextContent('Delete "Untitled image" from the library?');
    await userEvent.click(within(confirm).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.calls).toHaveLength(0);
  });

  it('asks for a name when renaming, shows a failed rename inside the dialog and cancels', async () => {
    const api = mockApi({ [`PUT ${S}/assets/a1`]: { status: 409, body: { error: 'Someone else changed this image.' } } });
    library(view());
    await menu('Main logo', 'Rename');
    const dialog = await screen.findByRole('dialog', { name: 'Rename image' });
    fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: '   ' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Rename' }));
    expect(await within(dialog).findByText('Enter a name.')).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
    fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'Logo' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Rename' }));
    expect(await within(dialog).findByText('Someone else changed this image.')).toBeInTheDocument();
    // The error stays in the dialog, not on the page.
    expect(screen.getAllByText('Someone else changed this image.')).toHaveLength(1);
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows a failed action without a reason, and closes it', async () => {
    mockApi({ [`PUT ${S}/logo`]: () => { throw 'offline'; } });
    library(view());
    await menu('Main logo', 'Use as email logo');
    const alert = (await screen.findByText('That did not work. Try again.')).closest('[role="alert"]') as HTMLElement;
    fireEvent.click(within(alert).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByText('That did not work. Try again.')).not.toBeInTheDocument());
  });

  it('replaces nothing when the pick is empty or the upload fails', async () => {
    const api = mockApi({});
    library(view());
    const input = screen.getByTestId('brand-replace-input') as HTMLInputElement;
    const click = vi.spyOn(input, 'click').mockImplementation(() => {});
    fireEvent.change(input, { target: { files: [png('stray.png')] } });
    await menu('Main logo', 'Replace file');
    expect(click).toHaveBeenCalled();
    fireEvent.change(input, { target: { files: [] } });
    await menu('Main logo', 'Replace file');
    fireEvent.change(input, { target: { files: [new File(['svg'], 'logo.svg', { type: 'image/svg+xml' })] } });
    expect(await screen.findByText('logo.svg: this file type is not supported here.')).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });
});

describe('A brand shelf', () => {
  const actions = { preview: vi.fn(), toggleLogo: vi.fn(), replace: vi.fn(), rename: vi.fn(), refile: vi.fn(), remove: vi.fn() };
  const shelf = (onUpload = vi.fn()) => renderPage(
    <BrandAssetGroup shelf={SHELVES[2]!} assets={[asset({ kind: 'image', name: 'Team' })]} primaryLogoId={null} orgLogoLabel="" busy={false} manage full={false} onUpload={onUpload} actions={actions} />,
    { session: owner, definition },
  );

  it('opens the file picker, and ignores a pick without files', async () => {
    const onUpload = vi.fn();
    shelf(onUpload);
    const input = screen.getByTestId('brand-upload-image') as HTMLInputElement;
    const click = vi.spyOn(input, 'click').mockImplementation(() => {});
    fireEvent.click(screen.getByRole('button', { name: 'Upload images' }));
    expect(click).toHaveBeenCalled();
    fireEvent.change(input, { target: { files: null } });
    fireEvent.change(input, { target: { files: [] } });
    expect(onUpload).not.toHaveBeenCalled();
  });

  it('previews from the menu and closes the menu with Escape', async () => {
    shelf();
    await menu('Team', 'Preview');
    expect(actions.preview).toHaveBeenCalledWith(expect.objectContaining({ name: 'Team' }));
    await userEvent.click(screen.getByRole('button', { name: 'Actions for Team' }));
    expect(screen.getAllByRole('menuitem').map((m) => m.textContent)).toEqual(['Preview', 'Replace file', 'Rename', 'Move to Logos', 'Move to Banners', 'Delete']);
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
  });
});
