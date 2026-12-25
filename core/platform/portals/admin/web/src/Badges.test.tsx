import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { Badges, ruleText } from './Badges.tsx';
import { ADMIN, definition, M, member, owner } from './fixtures.ts';

const upload = vi.hoisted(() => vi.fn());
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), uploadFile: upload }));

const veteran = record({ title: 'Veteran', condition: 'tenure-days', threshold: 365, active: true }, { id: 'g1', version: 2 });
const finance = record({ name: 'Finance team', key: 'finance' }, { id: 'r1' });
const pageOf = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const routes = (badges: unknown[]) => ({
  [`GET ${M}/badges`]: pageOf(badges),
  [`GET ${M}/roles`]: pageOf([finance]),
  [`GET ${M}/categories`]: pageOf([]),
});
const page = (session = owner) => renderPage(<Badges title="Badges" />, { session });

describe('Badges', () => {
  beforeEach(() => upload.mockReset());

  it('words each rule', () => {
    expect(ruleText(veteran.values)).toBe('Days as a member: 365 days');
    expect(ruleText({ condition: 'role-granted', role: 'r1' }, { role: 'Finance team' })).toBe('Is given a role: Finance team');
    expect(ruleText({ condition: 'manual' })).toBe('Given by an admin');
  });

  it('lists badges and an empty state', async () => {
    mockApi(routes([veteran]));
    const { unmount } = page(member);
    expect(await screen.findByText('Days as a member: 365 days')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'New badge' })).not.toBeInTheDocument();
    unmount();
    mockApi(routes([]));
    page();
    expect(await screen.findByText('No badges yet.')).toBeInTheDocument();
  });

  it('gives a badge by hand, with a reason', async () => {
    const off = record({ title: 'Old one', condition: 'manual', active: false }, { id: 'g9' });
    const GIVE = `POST ${ADMIN}/badge-awards`;
    const people = [{ email: 'ravi@acme.com', name: 'Ravi Shah', role: 'member' }];
    const api = mockApi({ ...routes([veteran, off]), ['GET /api/o/acme/staff']: { items: people, total: 1, page: 1, pageSize: 20 }, [GIVE]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { email: 'They hold this badge already.' } } } });
    renderPage(<Badges title="Badges" />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Give a badge' }));
    const dialog = within(screen.getByRole('dialog'));
    await userEvent.click(dialog.getByRole('button', { name: 'Give badge' }));
    expect(await dialog.findByText('Choose a badge')).toBeInTheDocument();
    expect(dialog.getByText('Choose who gets it')).toBeInTheDocument();
    await userEvent.click(dialog.getByLabelText('Badge'));
    expect(screen.queryByRole('option', { name: 'Old one' })).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole('option', { name: 'Veteran' }));
    await userEvent.click(dialog.getByRole('combobox', { name: 'Who gets it' }));
    await userEvent.click(await screen.findByRole('option', { name: /Ravi Shah/ }));
    await userEvent.click(dialog.getByLabelText('Clear'));
    await userEvent.click(dialog.getByRole('combobox', { name: 'Who gets it' }));
    await userEvent.click(await screen.findByRole('option', { name: /Ravi Shah/ }));
    await userEvent.type(dialog.getByLabelText('Reason'), 'Great quarter');
    await userEvent.click(dialog.getByRole('button', { name: 'Give badge' }));
    expect(await dialog.findByText('They hold this badge already.')).toBeInTheDocument();
    api.set(GIVE, { status: 201, body: record({}) });
    await userEvent.click(dialog.getByRole('button', { name: 'Give badge' }));
    expect(await screen.findByText('Badge given.')).toBeInTheDocument();
    expect(api.to(GIVE)[1]?.body).toEqual({ badge: 'g1', email: 'ravi@acme.com', reason: 'Great quarter' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Give a badge' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  }, 30000);

  it('gives the earned badges at once', async () => {
    const CHECK = `POST ${ADMIN}/badge-awards/check`;
    for (const [answer, said] of [[{ given: 2 }, 'Badges given: 2.'], [{ given: 0 }, 'Nobody earned a new badge.'], [{ status: 500, body: { error: 'Badges are down' } }, 'Badges are down']] as const) {
      mockApi({ ...routes([veteran]), [CHECK]: answer });
      const { unmount } = page();
      await userEvent.click(await screen.findByRole('button', { name: 'Check now' }));
      expect(await screen.findByText(said, {}, { timeout: 15000 })).toBeInTheDocument();
      unmount();
    }
  }, 60000);

  it('asks only for what the condition needs', async () => {
    const api = mockApi({ ...routes([]), [`POST ${M}/badges`]: veteran });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'New badge' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).queryByLabelText('Days')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByLabelText('Earned by'));
    await userEvent.click(await screen.findByRole('option', { name: 'Days as a member' }));
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Veteran');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add badge' }));
    expect(await within(dialog).findByText('Enter a whole number from 1 to 100000')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Days'), '365');
    fireEvent.change(within(dialog).getByLabelText('Image'), { target: { files: [new File(['x'], 'notes.txt', { type: 'text/plain' })] } });
    expect(await within(dialog).findByText('Upload an image')).toBeInTheDocument();
    expect(upload).not.toHaveBeenCalled();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add badge' }));
    await screen.findByRole('button', { name: 'New badge' });
    expect(api.to(`POST ${M}/badges`)[0]?.body).toEqual({
      values: { title: 'Veteran', description: '', condition: 'tenure-days', threshold: 365, role: null, category: null, active: true, image: null },
    });
  });

  it('needs a role for a role badge', async () => {
    const api = mockApi({ ...routes([]), [`POST ${M}/badges`]: veteran });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'New badge' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Money minds');
    await userEvent.click(within(dialog).getByLabelText('Earned by'));
    await userEvent.click(await screen.findByRole('option', { name: 'Is given a role' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add badge' }));
    expect(await within(dialog).findByText('Choose the role that earns it')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByLabelText('Role'));
    await userEvent.click(await screen.findByRole('option', { name: 'Finance team' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add badge' }));
    await screen.findByRole('button', { name: 'New badge' });
    expect((api.to(`POST ${M}/badges`)[0]?.body as { values: Record<string, unknown> }).values).toMatchObject({ condition: 'role-granted', role: 'r1', threshold: null });
  });

  it('uploads an image', async () => {
    upload.mockResolvedValue({ id: 'f1', name: 'star.png', mime: 'image/png', size: 10 });
    mockApi(routes([veteran]));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Veteran' }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Image'), { target: { files: [new File(['x'], 'star.png', { type: 'image/png' })] } });
    expect(await within(dialog).findByText('Image: star.png')).toBeInTheDocument();
    expect(upload.mock.calls[0]?.[2]).toEqual({ module: 'badges', field: 'image' });
  });
});

describe('Badges, more cases', () => {
  beforeEach(() => upload.mockReset());
  const potter = record(
    { title: 'Potter', description: 'Busy at the wheel', condition: 'category-activity', threshold: 5, category: 'c1', active: false, image: { id: 'f9', name: 'pot.png', mime: 'image/png', size: 1 } },
    { id: 'g2', version: 6, refs: { category: { id: 'c1', title: 'Pottery', deleted: false } } },
  );
  const pottery = record({ name: 'Pottery' }, { id: 'c1' });

  it('words unknown and category rules', () => {
    expect(ruleText({ condition: 'mystery' })).toBe('mystery');
    expect(ruleText(potter.values, { category: 'Pottery' })).toBe('Activity in a category: Pottery: 5 times');
    expect(ruleText({ condition: 'category-activity' })).toBe('Activity in a category');
  });

  it('shows a failed load, and an empty answer as no badges', async () => {
    mockApi({ [`GET ${M}/badges`]: { status: 500, body: { error: 'Badges are down' } } });
    const { unmount } = page();
    expect(await screen.findByText('Badges are down')).toBeInTheDocument();
    unmount();
    mockApi({ [`GET ${M}/badges`]: null });
    page();
    expect(await screen.findByText('No badges yet.')).toBeInTheDocument();
  });

  it('shows the image, the description and a badge that is off', async () => {
    mockApi(routes([potter]));
    page();
    expect(await screen.findByText('Activity in a category: Pottery: 5 times')).toBeInTheDocument();
    expect(screen.getByText('Busy at the wheel')).toBeInTheDocument();
    expect(screen.getByText('Off')).toBeInTheDocument();
    expect(document.querySelector('img')?.getAttribute('src')).toContain('f9');
  });

  it('edits a category badge and saves it at its version', async () => {
    const api = mockApi({ ...routes([potter]), [`GET ${M}/categories`]: pageOf([pottery]), [`PUT ${M}/badges/g2`]: potter });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Potter' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Image: pot.png')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByLabelText('Category'));
    expect(await screen.findByRole('option', { name: 'Pottery' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: 'Pottery' }));
    await userEvent.type(within(dialog).getByLabelText('Description'), '!');
    await userEvent.click(within(dialog).getByLabelText('Members can earn it'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${M}/badges/g2`)[0]?.body).toEqual({
      values: {
        title: 'Potter', description: 'Busy at the wheel!', condition: 'category-activity', threshold: 5, role: null, category: 'c1', active: true,
        image: { id: 'f9', name: 'pot.png', mime: 'image/png', size: 1 },
      },
      version: 6,
    });
  });

  it('needs a category for a category badge', async () => {
    mockApi(routes([]));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'New badge' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Regular');
    await userEvent.click(within(dialog).getByLabelText('Earned by'));
    await userEvent.click(await screen.findByRole('option', { name: 'Activity in a category' }));
    await userEvent.type(within(dialog).getByLabelText('Times'), '3');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add badge' }));
    expect(await within(dialog).findByText('Choose the category')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('offers no roles when they cannot be loaded', async () => {
    mockApi({ ...routes([]), [`GET ${M}/roles`]: { status: 500, body: { error: 'Roles are down' } } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'New badge' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByLabelText('Earned by'));
    await userEvent.click(await screen.findByRole('option', { name: 'Is given a role' }));
    await userEvent.click(within(dialog).getByLabelText('Role'));
    expect(screen.queryAllByRole('option')).toHaveLength(0);
  });

  it('shows failed uploads and ignores an empty pick', async () => {
    upload.mockRejectedValueOnce(new Error('File too large')).mockRejectedValueOnce('offline');
    mockApi(routes([]));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'New badge' }));
    const input = within(screen.getByRole('dialog')).getByLabelText('Image');
    fireEvent.change(input, { target: { files: [] } });
    expect(upload).not.toHaveBeenCalled();
    fireEvent.change(input, { target: { files: [new File(['x'], 'big.png', { type: 'image/png' })] } });
    expect(await screen.findByText('File too large')).toBeInTheDocument();
    fireEvent.change(input, { target: { files: [new File(['x'], 'big.png', { type: 'image/png' })] } });
    expect(await screen.findByText('Something went wrong')).toBeInTheDocument();
  });

  it('deletes a badge, or keeps it on cancel', async () => {
    const api = mockApi({ ...routes([veteran]), [`DELETE ${M}/badges/g1`]: null });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Veteran' }));
    expect(within(screen.getByRole('dialog')).getByText('Delete “Veteran”? Members stop earning it.')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete Veteran' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${M}/badges/g1`)[0]?.query.get('version')).toBe('2');
  });
});
