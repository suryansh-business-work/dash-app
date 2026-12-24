/** The media library: folders, uploads, files from the web, and what happens to a picked file. */
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { createEvent, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { API, definition, member } from '../fixtures.ts';
import { choose } from '../planner/fixtures.ts';
import { fileSchema } from '../schemas.ts';
import type { Library, MediaDetail, MediaFile } from './api.ts';
import { Media } from './Media.tsx';

vi.setConfig({ testTimeout: 40_000 });
afterEach(() => vi.unstubAllGlobals());

const M = `${API}/media`;
const png = { id: 'f1', name: 'shop.png', mime: 'image/png', size: 2048 };
const file = (id: string, values: object, used = 0): MediaFile => ({ ...record({ tags: [], ...values } as never, { id }), used });
const shop = file('m1', { name: 'Shop', kind: 'photo', file: png, altText: 'Our door', folder: 'Brand', tags: ['door'], cameFrom: 'https://a.example/shop.png' }, 2);
const price = file('m2', { name: 'Prices', kind: 'document', file: { ...png, id: 'f2', name: 'prices.pdf', mime: 'application/pdf' } });
const clip = file('m3', { name: 'Clip', kind: 'video', address: 'https://cdn.example/clip.mp4' });
const bare = file('m4', { name: 'Lost', kind: 'logo' }, 1);
const library = (more: Partial<Library> = {}): Library => ({
  folder: '', top: 4, all: 4, files: [shop, price, clip, bare], total: 4, page: 1, pageSize: 48, tags: ['door', 'menu'],
  folders: [{ path: 'Brand', name: 'Brand', parent: '', files: 1 }, { path: 'Brand/Logos', name: 'Logos', parent: 'Brand', files: 0 }, { path: 'Events', name: 'Events', parent: '', files: 0 }], ...more,
});
const seen = (f: MediaFile, more: Partial<MediaDetail> = {}): MediaDetail => ({ file: f, width: null, height: null, usedIn: [], ...more });
const show = (routes: Record<string, unknown>, path = '/o/acme/media') => {
  const api = mockApi({ [`GET ${M}/library`]: library(), ...routes });
  renderPage(<Media title="Media library" />, { definition, session: member, path });
  return api;
};
const press = async (name: string | RegExp, scope?: HTMLElement) => userEvent.click(await (scope ? within(scope) : screen).findByRole('button', { name }));
const dialog = (name: string) => screen.findByRole('dialog', { name });
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
const card = (title: string) => within(screen.getByRole('navigation', { name: 'Folders' })).getByText(title).closest<HTMLElement>('[draggable]')!;
const drag = (from: string, to: HTMLElement) => {
  let id = '';
  const dataTransfer = { setData: (_: string, v: string) => { id = v; }, getData: () => id };
  for (const [kind, el] of [['dragStart', card(from)], ['dragOver', to], ['drop', to]] as const) fireEvent(el, createEvent[kind](el, { dataTransfer } as never));
};

describe('The library', () => {
  it('shows files in folders, and narrows them', async () => {
    const api = show({});
    expect(await screen.findByRole('img', { name: 'Our door' })).toHaveAttribute('src', `${API}/files/f1`);
    expect(screen.getByText('PDF')).toBeInTheDocument();
    expect(screen.getByText('Video')).toBeInTheDocument();
    expect(screen.getByText('No file')).toBeInTheDocument();
    expect(screen.getByText('Used 2 times')).toBeInTheDocument();
    const asked = () => Object.fromEntries(api.to(`GET ${M}/library`).at(-1)!.query);
    expect(asked()).toEqual({ q: '', kind: '', tag: '', folder: '', page: '1', everywhere: 'false' });
    await userEvent.click(screen.getByRole('switch', { name: 'In every folder' }));
    expect(await screen.findByText('Brand · Used 2 times')).toBeInTheDocument();
    await choose('For', 'Photo');
    await choose('Tag', 'menu');
    api.set(`GET ${M}/library`, library({ files: [], total: 0 }));
    await userEvent.type(screen.getByLabelText('Search files'), 'cup');
    expect(await screen.findByText(/^No file fits\./)).toBeInTheDocument();
    await waitFor(() => expect(asked()).toEqual({ q: 'cup', kind: 'photo', tag: 'menu', folder: '', page: '1', everywhere: 'true' }));
  });

  it('goes into folders and back, and turns pages', async () => {
    const api = show({ [`GET ${M}/library`]: library({ total: 60 }) });
    await userEvent.click(await screen.findByText('Logos'));
    expect(await screen.findByText('Logos', { selector: '[aria-current=page]' })).toBeInTheDocument();
    const way = screen.getByRole('navigation', { name: 'Where you are' });
    await press('Brand', way);
    await waitFor(() => expect(within(way).queryByText('Logos')).toBeNull());
    await press('Library', way);
    await userEvent.click(screen.getByText('Events'));
    await press(/^Top of the library/);
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(api.to(`GET ${M}/library`).at(-1)?.query.get('page')).toBe('2'));
  });

  it('says when it cannot load, and leaves a folder that is gone', async () => {
    const down = { status: 500, body: { error: 'The library is away' } };
    const api = show({ [`GET ${M}/library`]: down });
    expect(await screen.findByText('The library is away')).toBeInTheDocument();
    api.set(`GET ${M}/library`, library({ files: [], total: 0, folders: [] }));
    await press('Try again');
    expect(await screen.findByText(/^No files here yet\./)).toBeInTheDocument();
    expect(screen.getByText('No folders yet.')).toBeInTheDocument();
    api.set(`GET ${M}/library`, down);
    await userEvent.click(screen.getByRole('switch', { name: 'In every folder' }));
    expect(await screen.findByText('The library is away')).toBeInTheDocument();
  });

  it('opens the top when a folder in the address does not exist', async () => {
    const odd = file('m5', { name: 'Odd', kind: null, file: png });
    const api = show({ [`GET ${M}/m5/detail`]: seen(odd), [`GET ${M}/library`]: ({ query }: { query: URLSearchParams }) => (query.get('folder') ? { status: 404, body: { error: 'No such folder' } } : library({ files: [odd] })) }, '/o/acme/media?folder=Old');
    expect(await screen.findByText('No such folder')).toBeInTheDocument();
    await press('Try again');
    expect(await screen.findByRole('img', { name: 'Odd' })).toBeInTheDocument();
    expect(api.to(`GET ${M}/library`).at(-1)?.query.get('folder')).toBe('');
    await press('Open Odd');
    expect(within(await dialog('Odd')).queryByText('For')).toBeNull();
  });
});

describe('Folders', () => {
  it('are made, renamed and removed', async () => {
    const api = show({ [`POST ${M}/folders`]: { status: 422, body: { error: 'Check', fields: { path: 'There is one with this name' } } }, [`POST ${M}/folders/move`]: { path: 'Events/Marks', files: 1 }, [`POST ${M}/folders/remove`]: { path: 'Brand/Logos', files: 0 } });
    await press('Add at top');
    let d = await dialog('New folder');
    await press('Make folder', d);
    expect(await within(d).findByText('Give the folder a name')).toBeInTheDocument();
    await userEvent.type(within(d).getByLabelText('Name'), 'Menu');
    await press('Make folder', d);
    expect(await within(d).findByText('There is one with this name')).toBeInTheDocument();
    api.set(`POST ${M}/folders`, { status: 500, body: { error: 'It is down' } });
    await press('Make folder', d);
    expect(await within(d).findByText('It is down')).toBeInTheDocument();
    api.set(`POST ${M}/folders`, { path: 'Brand/Logos' });
    await choose('Inside', 'Brand', d);
    await press('Make folder', d);
    await gone();
    expect(api.to(`POST ${M}/folders`).at(-1)?.body).toEqual({ path: 'Brand/Menu' });

    await userEvent.click(within(card('Logos')).getByText('Logos'));
    await press('Change folder');
    d = await dialog('Change Logos');
    await userEvent.click(within(d).getByLabelText('Inside'));
    expect(screen.queryByRole('option', { name: 'Brand/Logos' })).toBeNull();
    await userEvent.click(await screen.findByRole('option', { name: 'Events' }));
    await userEvent.clear(within(d).getByLabelText('Name'));
    await userEvent.type(within(d).getByLabelText('Name'), 'Marks');
    await press('Save', d);
    await gone();
    expect(api.to(`POST ${M}/folders/move`)[0]?.body).toEqual({ from: 'Brand/Logos', path: 'Events/Marks' });

    await userEvent.click(within(card('Logos')).getByText('Logos'));
    await press('Remove folder');
    await press('Cancel', await dialog('Remove the folder Logos?'));
    await gone();
    await press('Remove folder');
    await press('Remove folder', await dialog('Remove the folder Logos?'));
    expect(await screen.findByText('Folder removed.')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`GET ${M}/library`).at(-1)?.query.get('folder')).toBe('Brand'));
    await press('Add under Events');
    d = await dialog('New folder');
    expect(within(d).getByLabelText('Inside')).toHaveTextContent('Events');
    await press('Cancel', d);
  });

  it('move when dragged onto another one, or to the top', async () => {
    const api = show({ [`POST ${M}/folders/move`]: { path: 'Events/Brand', files: 1 } });
    await screen.findByText('Brand');
    drag('Brand', card('Events'));
    expect(await screen.findByText('Folder moved.')).toBeInTheDocument();
    await userEvent.click(within(card('Logos')).getByText('Logos'));
    await screen.findByRole('button', { name: 'Change folder' });
    drag('Logos', screen.getByText('Drop a card here to move it to the top.').parentElement!);
    await waitFor(() => expect(api.to(`POST ${M}/folders/move`).map((c) => c.body)).toEqual([{ from: 'Brand', path: 'Events/Brand' }, { from: 'Brand/Logos', path: 'Logos' }]));
    // The open folder is followed to its new place.
    await waitFor(() => expect(api.to(`GET ${M}/library`).at(-1)?.query.get('folder')).toBe('Logos'));
  });
});

describe('Files', () => {
  it('are uploaded one after another', async () => {
    const sent: string[] = [];
    class FakeXhr {
      status = 200;
      responseText = '';
      upload: { onprogress?: (e: object) => void } = {};
      onload = () => {};
      open(_: string, url: string) { sent.push(url); }
      setRequestHeader() {}
      send(form: FormData) {
        const name = (form.get('file') as File).name;
        this.upload.onprogress!({ lengthComputable: true, loaded: 1, total: 2 });
        this.responseText = JSON.stringify(name.endsWith('.pdf') ? { ...png, mime: 'application/pdf' } : png);
        setTimeout(() => this.onload(), 0);
      }
    }
    const api = show({ [`POST ${API}/m/media`]: shop }, '/o/acme/media?folder=Brand');
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const input = await screen.findByTestId('media-upload');
    const click = vi.spyOn(input, 'click').mockImplementation(() => undefined);
    await press('Upload');
    expect(click).toHaveBeenCalled();
    await userEvent.upload(input, [new File(['x'], 'shop.png', { type: 'image/png' }), new File(['x'], 'menu.pdf', { type: 'application/pdf' })]);
    expect(await screen.findByText('menu.pdf is in the library.')).toBeInTheDocument();
    expect(sent[0]).toBe(`${API}/files?module=media&field=file`);
    expect(api.to(`POST ${API}/m/media`).map((c) => (c.body as { values: object }).values)).toMatchObject([{ name: 'shop.png', kind: 'photo', folder: 'Brand' }, { name: 'menu.pdf', kind: 'document', folder: 'Brand' }]);
    await waitFor(() => expect(screen.getByRole('button', { name: 'Upload' })).toBeEnabled());
    await press(/^Top of the library/);
    await userEvent.upload(await screen.findByTestId('media-upload'), new File(['x'], 'top.png', { type: 'image/png' }));
    await waitFor(() => expect(api.to(`POST ${API}/m/media`).at(-1)?.body).toMatchObject({ values: { name: 'top.png', folder: null } }));
  });

  it('come from a web address', async () => {
    const api = show({ [`POST ${M}/import`]: { status: 422, body: { error: 'Check', fields: { url: 'The other site answered 404 instead of a file.' } } } });
    await press('Import from the web');
    const d = await dialog('Import from the web');
    await press('Import', d);
    expect(await within(d).findByText('Paste the address of the file')).toBeInTheDocument();
    await userEvent.type(within(d).getByLabelText('Address of the file'), 'https://a.example/shop.png');
    await userEvent.type(within(d).getByLabelText('Tags'), 'door{Enter}');
    await press('Import', d);
    expect(await within(d).findByText('The other site answered 404 instead of a file.')).toBeInTheDocument();
    api.set(`POST ${M}/import`, { file: shop });
    await press('Import', d);
    expect(await screen.findByText('Shop is in the library.')).toBeInTheDocument();
    expect(api.to(`POST ${M}/import`).at(-1)?.body).toEqual({ url: 'https://a.example/shop.png', name: '', folder: '', kind: 'photo', tags: ['door'], altText: '' });
  });

  it('come from a stock service', async () => {
    const photo = (title: string, n: number, more = {}) => ({ title, author: '', license: '', link: '', source: { kind: 'stock', url: `https://stock.example/${n}.jpg`, name: title, mime: 'image/jpeg', thumb: '', ms: 0 }, ...more });
    const bean = photo('Beans', 1, { author: 'Ann', license: 'Free', link: 'https://stock.example/1' });
    const S = `POST ${API}/reels/stock`;
    const api = show({ [S]: { items: [bean, photo('', 2)] }, [`POST ${M}/import`]: { file: shop } });
    await press('Stock photos and videos');
    const d = await dialog('Stock photos and videos');
    await press('Search', d);
    expect(await within(d).findByText('Say what you look for')).toBeInTheDocument();
    await userEvent.type(within(d).getByLabelText('Look for'), 'coffee');
    await press('Search', d);
    expect(await within(d).findByRole('link', { name: 'Ann · Free' })).toHaveAttribute('href', 'https://stock.example/1');
    expect(within(d).getByText('Where it comes from')).toBeInTheDocument();
    expect(api.to(S)[0]?.body).toEqual({ query: 'coffee', kind: 'photos' });
    await press('Add Beans', d);
    await waitFor(() => expect(within(d).getByRole('button', { name: 'Add Beans' })).toHaveTextContent('In the library'));
    expect(api.to(`POST ${M}/import`)[0]?.body).toEqual({ url: 'https://stock.example/1.jpg', name: 'Beans', folder: '', kind: 'photo', tags: ['stock'], altText: 'Beans' });
    api.set(`POST ${M}/import`, { status: 422, body: { error: 'That file is too large.' } });
    await press('Add File without a title', d);
    expect(await screen.findByText('That file is too large.')).toBeInTheDocument();
    expect(api.to(`POST ${M}/import`)[1]?.body).toMatchObject({ name: 'Stock file', altText: '' });
    api.set(S, { items: [] });
    await choose('Kind', 'Videos', d);
    await press('Search', d);
    expect(await within(d).findByText('Nothing found for that.')).toBeInTheDocument();
    expect(api.to(S)[1]?.body).toEqual({ query: 'coffee', kind: 'videos' });
    await press('Close', d);
    await gone();
  });

  it('move and are deleted together, after a warning when they are in use', async () => {
    const api = show({ [`POST ${M}/move`]: { moved: 2 }, [`POST ${M}/remove`]: { deleted: 1 } });
    const pick = async (...names: string[]) => {
      for (const n of names) await userEvent.click(await screen.findByRole('checkbox', { name: `Pick ${n}` }));
    };
    await pick('Shop', 'Prices');
    const bar = await screen.findByRole('group', { name: 'Picked files' });
    expect(within(bar).getByText('2 files picked')).toBeInTheDocument();
    await press('Move', bar);
    const d = await dialog('Move 2 files');
    await choose('To', 'Events', d);
    await press('Move', d);
    expect(await screen.findByText('2 files moved.')).toBeInTheDocument();
    expect(api.to(`POST ${M}/move`)[0]?.body).toEqual({ ids: ['m1', 'm2'], folder: 'Events' });
    await gone();
    await pick('Shop', 'Prices', 'Shop');
    await press('Delete');
    const ask = await dialog('Delete 1 file?');
    expect(within(ask).getByText(/^Nothing uses what you delete/)).toBeInTheDocument();
    await press('Cancel', ask);
    await gone();
    await press('Clear');
    expect(screen.queryByRole('group', { name: 'Picked files' })).toBeNull();
    await pick('Shop');
    await press('Delete');
    expect(await screen.findByText(/^2 places still use what you delete/)).toBeInTheDocument();
    await press('Delete', await dialog('Delete 1 file?'));
    expect(await screen.findByText('1 file deleted.')).toBeInTheDocument();
    expect(api.to(`POST ${M}/remove`)[0]?.body).toEqual({ ids: ['m1'] });
  });
});

describe('One file', () => {
  it('shows what it is, where it is used, and copies its public address', async () => {
    const usedIn = [{ module: 'banners', id: 'b1', title: 'Winter', status: 'active' }, { module: 'gone', id: 'g1', title: null, status: null }];
    const api = show({ [`GET ${M}/m1/detail`]: { status: 500, body: { error: 'Not now' } }, [`POST ${M}/m1/address`]: { url: 'https://p.example/a.png' } });
    const user = userEvent.setup();
    await press('Open Shop');
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    api.set(`GET ${M}/m1/detail`, seen(shop, { width: 640, height: 320, usedIn }));
    await press('Try again');
    const d = await dialog('Shop');
    for (const text of ['shop.png', 'Photo', 'Brand', '2 KB · 640 × 320 px', 'door', 'Our door', 'Used in (2)']) expect(within(d).getByText(text)).toBeInTheDocument();
    expect(within(d).getByRole('link', { name: 'Winter' })).toHaveAttribute('href', '/o/acme/banners');
    expect(within(d).getByRole('link', { name: 'Without a name' })).toBeInTheDocument();
    expect(within(d).getByRole('link', { name: 'https://a.example/shop.png' })).toBeInTheDocument();
    expect(within(d).getByRole('link', { name: 'Open the file' })).toHaveAttribute('href', `${API}/files/f1`);
    await user.click(within(d).getByRole('button', { name: 'Copy public address' }));
    expect(await screen.findByText('Public address copied.')).toBeInTheDocument();
    expect(await navigator.clipboard.readText()).toBe('https://p.example/a.png');
  });

  it('is changed, moved and deleted from its page', async () => {
    const api = show({ [`GET ${M}/m1/detail`]: seen(shop), [`PUT ${API}/m/media/m1`]: shop, [`POST ${M}/move`]: { moved: 1 }, [`POST ${M}/remove`]: { deleted: 1 } });
    await press('Open Shop');
    await press('Change', await dialog('Shop'));
    let d = await dialog('Change file');
    await userEvent.clear(within(d).getByLabelText('Name'));
    await press('Save', d);
    expect(await within(d).findByText('Give the file a name')).toBeInTheDocument();
    await userEvent.type(within(d).getByLabelText('Name'), 'Door');
    await choose('For', 'Logo', d);
    await press('Save', d);
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/m/media/m1`)[0]?.body).toMatchObject({ values: { name: 'Door', kind: 'logo', folder: 'Brand', tags: ['door'], altText: 'Our door' }, version: 1 });
    await gone();
    await press('Open Shop');
    await press('Move', await dialog('Shop'));
    d = await dialog('Move 1 file');
    await press('Move', d);
    expect(await screen.findByText('1 file moved.')).toBeInTheDocument();
    await gone();
    await press('Open Shop');
    await press('Delete', await dialog('Shop'));
    await press('Delete', await dialog('Delete 1 file?'));
    expect(await screen.findByText('1 file deleted.')).toBeInTheDocument();
    await gone();
    await press('Open Shop');
    await press('Close', await dialog('Shop'));
    await gone();
  });

  it('plays a video from its address, which can change', async () => {
    const api = show({ [`GET ${M}/m3/detail`]: seen(clip), [`PUT ${API}/m/media/m3`]: clip });
    const user = userEvent.setup();
    await press('Open Clip');
    const d = await dialog('Clip');
    expect(within(d).getByLabelText('Clip')).toHaveAttribute('src', 'https://cdn.example/clip.mp4');
    expect(within(d).getByText('Top of the library')).toBeInTheDocument();
    expect(within(d).getByText('No banner, post, campaign or link uses it.')).toBeInTheDocument();
    await user.click(within(d).getByRole('button', { name: 'Copy public address' }));
    await waitFor(async () => expect(await navigator.clipboard.readText()).toBe('https://cdn.example/clip.mp4'));
    await press('Change', d);
    const form = await dialog('Change file');
    expect(within(form).queryByLabelText('For')).toBeNull();
    await userEvent.clear(within(form).getByLabelText('Video address'));
    await press('Save', form);
    expect(await within(form).findByText('Give the video\'s address')).toBeInTheDocument();
    await userEvent.type(within(form).getByLabelText('Video address'), 'https://cdn.example/new.mp4');
    await press('Save', form);
    await waitFor(() => expect(api.to(`PUT ${API}/m/media/m3`)[0]?.body).toMatchObject({ values: { address: 'https://cdn.example/new.mp4' } }));
    expect(fileSchema.isValidSync({ name: 'A', kind: 'photo', address: '' })).toBe(true);
  });
});
