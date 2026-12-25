import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { Categories, toNodes } from './Categories.tsx';
import { ADMIN, M, member, owner } from './fixtures.ts';

const upload = vi.hoisted(() => vi.fn());
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), uploadFile: upload }));

const arts = record({ name: 'Arts', level: 'super', slug: 'arts', sortOrder: 1, active: true }, { id: 'c1', version: 4 });
const pottery = record({ name: 'Pottery', level: 'category', parent: 'c1', slug: 'pottery', sortOrder: 0, active: true }, { id: 'c2' });
const wheel = record({ name: 'Wheel', level: 'sub', parent: 'c2', slug: 'wheel', sortOrder: 0, active: false }, { id: 'c3' });
const pageOf = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const page = (session = owner) => renderPage(<Categories title="Categories" />, { session });

describe('Categories', () => {
  it('builds the tree from parent refs', () => {
    expect(toNodes([arts, wheel]).map((n) => [n.id, n.parentId, n.subtitle, n.badge])).toEqual([
      ['c1', null, 'Super category', undefined],
      ['c3', 'c2', 'Sub-category', 'Hidden'],
    ]);
    expect(toNodes([{ ...wheel, values: { ...wheel.values, locked: true } }])[0]?.badge).toBe('Hidden · Locked');
  });

  it('shows an empty tree', async () => {
    mockApi({ [`GET ${M}/categories`]: pageOf([]) });
    page();
    expect(await screen.findByText('No categories yet. Add a super category to start.')).toBeInTheDocument();
  });

  it('checks the fields and adds a category under a super category', async () => {
    const api = mockApi({ [`GET ${M}/categories`]: pageOf([arts]), [`POST ${ADMIN}/categories`]: pottery });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Add under Arts' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Under Arts')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'P');
    await userEvent.clear(within(dialog).getByLabelText('Order'));
    await userEvent.type(within(dialog).getByLabelText('Order'), '1.5');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await within(dialog).findByText('Name must be at least 2 characters')).toBeInTheDocument();
    expect(within(dialog).getByText('Use a whole number from 0 to 9999')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'ottery');
    await userEvent.clear(within(dialog).getByLabelText('Order'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    await screen.findByRole('button', { name: 'Arts' });
    expect(api.to(`POST ${ADMIN}/categories`)[0]?.body).toEqual({
      values: { name: 'Pottery', description: '', icon: '', iconDark: '', sortOrder: 0, active: true, image: null, gallery: [], level: 'category', parent: 'c1' },
    });
  });

  it('shows a sibling clash from the server under the name', async () => {
    mockApi({
      [`GET ${M}/categories`]: pageOf([arts]),
      [`POST ${ADMIN}/categories`]: { status: 422, body: { error: 'Some fields need attention', fields: { name: 'A sibling with that name already exists' } } },
    });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Add at top' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Arts');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await within(dialog).findByText('A sibling with that name already exists')).toBeInTheDocument();
  });

  it('stops at the third level', async () => {
    mockApi({ [`GET ${M}/categories`]: pageOf([arts, pottery, wheel]) });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Add under Wheel' }));
    expect(screen.getByText('A sub-category is the last level: it cannot have children.')).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('deletes a branch with what is under it', async () => {
    const api = mockApi({ [`GET ${M}/categories`]: pageOf([arts, pottery, wheel]), [`DELETE ${ADMIN}/categories/c1`]: { deleted: 3 } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Arts' }));
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Delete “Arts” and the 2 under it? This cannot be undone.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    await screen.findByRole('button', { name: 'Arts' });
    expect(api.to(`DELETE ${ADMIN}/categories/c1`)[0]?.query.get('version')).toBe('4');
  });

  it('lets members look without adding', async () => {
    mockApi({ [`GET ${M}/categories`]: pageOf([arts]) });
    page(member);
    expect(await screen.findByRole('button', { name: 'Arts' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add under Arts' })).not.toBeInTheDocument();
  });
});

describe('Categories, more cases', () => {
  beforeEach(() => upload.mockReset());
  const odd = record({ name: 'Loose', level: 'weird', active: true }, { id: 'c9' });
  const detailed = record(
    { name: 'Glaze', level: 'sub', parent: 'c2', slug: 'glaze', description: 'Colours and finishes', active: false, image: { id: 'f3', name: 'glaze.png', mime: 'image/png', size: 1 } },
    { id: 'c4', version: 2, refs: { parent: { id: 'c2', title: 'Pottery (ref)', deleted: false } } },
  );

  it('reads odd records as top-level cards in order 0', () => {
    expect(toNodes([odd]).map((n) => [n.subtitle, n.order, n.parentId])).toEqual([['Super category', 0, null]]);
  });

  it('shows a failed load, and an empty answer as an empty tree', async () => {
    mockApi({ [`GET ${M}/categories`]: { status: 500, body: { error: 'Categories are down' } } });
    const { unmount } = page();
    expect(await screen.findByText('Categories are down')).toBeInTheDocument();
    unmount();
    mockApi({ [`GET ${M}/categories`]: null });
    page();
    expect(await screen.findByText('No categories yet. Add a super category to start.')).toBeInTheDocument();
  });

  it('will not add under a card of unknown level, and the notice closes', async () => {
    mockApi({ [`GET ${M}/categories`]: pageOf([odd]) });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Add under Loose' }));
    const notice = screen.getByText('A sub-category is the last level: it cannot have children.');
    expect(notice).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('A sub-category is the last level: it cannot have children.')).not.toBeInTheDocument();
  });

  it('shows the details of a card and where its parent comes from', async () => {
    mockApi({ [`GET ${M}/categories`]: pageOf([arts, pottery, detailed, odd]) });
    page(member);
    await userEvent.click(await screen.findByRole('button', { name: 'Glaze' }));
    expect(screen.getByText('Pottery (ref)')).toBeInTheDocument();
    expect(screen.getByText('Colours and finishes')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Glaze' })).toHaveAttribute('src', expect.stringContaining('f3'));
    expect(screen.getAllByText('Hidden').length).toBeGreaterThan(0);
    await userEvent.click(screen.getByRole('button', { name: 'Pottery' }));
    expect(screen.getByText('Parent').nextElementSibling).toHaveTextContent('Arts');
    expect(screen.queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Loose' }));
    expect(screen.getByText('Parent').nextElementSibling).toHaveTextContent('—');
    expect(screen.getByText('Super category', { selector: '.MuiChip-label' })).toBeInTheDocument();
  });

  it('edits a card, uploads its image and saves it at its version', async () => {
    upload.mockResolvedValue({ id: 'f5', name: 'new.png', mime: 'image/png', size: 1 });
    const api = mockApi({ [`GET ${M}/categories`]: pageOf([arts, pottery, detailed]), [`PUT ${ADMIN}/categories/c4`]: detailed });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Glaze' }));
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Edit sub-category')).toBeInTheDocument();
    expect(within(dialog).getByText('Under Pottery')).toBeInTheDocument();
    expect(within(dialog).getByText('Image: glaze.png')).toBeInTheDocument();
    const input = within(dialog).getByLabelText('Image');
    fireEvent.change(input, { target: { files: [] } });
    fireEvent.change(input, { target: { files: [new File(['x'], 'n.txt', { type: 'text/plain' })] } });
    expect(await within(dialog).findByText('Upload an image')).toBeInTheDocument();
    fireEvent.change(input, { target: { files: [new File(['x'], 'new.png', { type: 'image/png' })] } });
    expect(await within(dialog).findByText('Image: new.png')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Description'), '!');
    await userEvent.type(within(dialog).getByLabelText('Icon'), 'palett');
    await userEvent.click(await screen.findByRole('option', { name: 'palette' }));
    await userEvent.type(within(dialog).getByLabelText('Icon on dark'), 'https://acme.com/dark.png');
    expect(dialog.querySelector('img[src="https://acme.com/dark.png"]')).not.toBeNull();
    await userEvent.click(within(dialog).getByLabelText('Shown to members'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${ADMIN}/categories/c4`)[0]?.body).toEqual({
      values: { name: 'Glaze', description: 'Colours and finishes!', icon: 'palette', iconDark: 'https://acme.com/dark.png', sortOrder: 0, active: true, image: { id: 'f5', name: 'new.png', mime: 'image/png', size: 1 }, gallery: [] },
      version: 2,
    });
  });

  it('shows failed uploads, and cancels an edit of a card with an unknown level', async () => {
    upload.mockRejectedValueOnce(new Error('Too large')).mockRejectedValueOnce('offline');
    mockApi({ [`GET ${M}/categories`]: pageOf([odd]) });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Loose' }));
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Edit super category')).toBeInTheDocument();
    const input = within(dialog).getByLabelText('Image');
    fireEvent.change(input, { target: { files: [new File(['x'], 'a.png', { type: 'image/png' })] } });
    expect(await within(dialog).findByText('Too large')).toBeInTheDocument();
    fireEvent.change(input, { target: { files: [new File(['x'], 'a.png', { type: 'image/png' })] } });
    expect(await within(dialog).findByText('Something went wrong')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('keeps up to ten pictures in the gallery', async () => {
    const shot = (n: number) => ({ id: `g${n}`, name: `shot${n}.png`, mime: 'image/png', size: 1 });
    const file = (n: number) => new File(['x'], `shot${n}.png`, { type: 'image/png' });
    const full = { ...arts, values: { ...arts.values, icon: 'brush', gallery: Array.from({ length: 9 }, (_, i) => shot(i)) } };
    upload.mockResolvedValue(shot(10));
    const api = mockApi({ [`GET ${M}/categories`]: pageOf([full]), [`PUT ${ADMIN}/categories/c1`]: full });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Arts' }));
    expect(screen.getByTestId('icon-brush')).toBeInTheDocument();
    expect(within(screen.getByRole('group', { name: 'Gallery' })).getAllByRole('img')).toHaveLength(9);
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    const dialog = screen.getByRole('dialog');
    const input = within(dialog).getByLabelText('Gallery');
    fireEvent.change(input, { target: { files: [file(10), file(11)] } });
    expect(await within(dialog).findByText('Use at most 10 images')).toBeInTheDocument();
    fireEvent.change(input, { target: { files: [file(10)] } });
    expect(await within(dialog).findByText('shot10.png')).toBeInTheDocument();
    expect(within(dialog).queryByText('Use at most 10 images')).not.toBeInTheDocument();
    await userEvent.click(within(within(dialog).getByText('shot0.png').closest('.MuiChip-root') as HTMLElement).getByTestId('CancelIcon'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${ADMIN}/categories/c1`)).toHaveLength(1));
    const { values } = api.to(`PUT ${ADMIN}/categories/c1`)[0]!.body as { values: { gallery: Array<{ id: string }> } };
    expect(values.gallery.map((g) => g.id)).toEqual(['g1', 'g2', 'g3', 'g4', 'g5', 'g6', 'g7', 'g8', 'g10']);
  });

  it('lets only an owner lock a card, which then keeps its name and cannot be deleted', async () => {
    const locked = { ...arts, values: { ...arts.values, locked: true } };
    const LOCK = `PUT ${ADMIN}/categories/c1/lock`;
    const api = mockApi({ [`GET ${M}/categories`]: pageOf([arts]), [LOCK]: locked });
    const { unmount } = page();
    await userEvent.click(await screen.findByRole('button', { name: 'Arts' }));
    api.set(`GET ${M}/categories`, pageOf([locked]));
    await userEvent.click(screen.getByRole('button', { name: 'Lock' }));
    expect(await screen.findByText('Category locked.')).toBeInTheDocument();
    expect(api.to(LOCK)[0]?.body).toEqual({ locked: true, version: 4 });
    expect(await screen.findByRole('button', { name: 'Unlock' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Delete' })).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    expect(within(screen.getByRole('dialog')).getByLabelText('Name')).toBeDisabled();
    expect(within(screen.getByRole('dialog')).getByText(/This category is locked/)).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    api.set(LOCK, { status: 403, body: { error: 'Only an owner can lock a category' } });
    await userEvent.click(screen.getByRole('button', { name: 'Unlock' }));
    expect(await screen.findByText('Only an owner can lock a category', {}, { timeout: 15000 })).toBeInTheDocument();
    api.set(LOCK, arts);
    await userEvent.click(screen.getByRole('button', { name: 'Unlock' }));
    await waitFor(() => expect(api.to(LOCK)).toHaveLength(3));
    expect(api.to(LOCK)[2]?.body).toEqual({ locked: false, version: 4 });
    unmount();
    mockApi({ [`GET ${M}/categories`]: pageOf([arts]) });
    page(sessionAs('admin', 'admin', 'meera@acme.com'));
    await userEvent.click(await screen.findByRole('button', { name: 'Arts' }));
    expect(screen.queryByRole('button', { name: 'Lock' })).not.toBeInTheDocument();
  }, 30000);

  it('adds a top-level category, or cancels the dialog', async () => {
    const api = mockApi({ [`GET ${M}/categories`]: pageOf([]), [`POST ${ADMIN}/categories`]: arts });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Add at top' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add at top' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('New super category')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Arts');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect((api.to(`POST ${ADMIN}/categories`)[0]?.body as { values: Record<string, unknown> }).values).toMatchObject({ level: 'super', parent: null });
  });

  it('deletes a card with nothing under it, or keeps it on cancel', async () => {
    const api = mockApi({ [`GET ${M}/categories`]: pageOf([arts, pottery, wheel]), [`DELETE ${ADMIN}/categories/c3`]: { deleted: 1 } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Wheel' }));
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    expect(within(screen.getByRole('dialog')).getByText('Delete “Wheel”? This cannot be undone.')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${ADMIN}/categories/c3`)).toHaveLength(1));
  });
});
