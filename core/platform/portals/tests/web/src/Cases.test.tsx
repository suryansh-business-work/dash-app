import type { Field } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { createEvent, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { stepsText, toForm } from './CaseDialog.tsx';
import { Cases } from './Cases.tsx';
import { API, casePage, caseRecord, definition, M, member, owner, page, PROJECTS, settings, STAFF } from './fixtures.ts';

const open = (path = '/o/acme/cases', session = member) => renderPage(<Cases title="Test cases" />, { definition, session, path });
const PAGE = `GET ${API}/cases/c1/page`;
const BOARD = `GET ${M('cases')}/board`;
const ONE = `${M('cases')}/c1`;
const bare = record({ title: 'Open the shop', project: 'p1', stage: 'to-write' }, { id: 'c2' });
const board = {
  columns: [
    { value: 'to-write', label: 'To write', total: 12, items: [bare] },
    { value: 'ready', label: 'Ready', total: 1, items: [caseRecord] },
    { value: '', label: 'Other', total: 0, items: [] },
  ],
};

describe('The form of a case', () => {
  const field = (type: Field['type']): Field => ({ key: 'x', label: 'X', type });
  it('reads stored values', () => {
    expect([toForm(field('boolean'), true), toForm(field('tags'), null), toForm(field('tags'), ['a']), toForm(field('number'), 5), toForm(field('text'), undefined)]).toEqual([true, [], ['a'], '5', '']);
  });
  it('keeps a step per line and drops empty ones', () => {
    expect(stepsText([{ action: ' Press\n Pay ', expected: 'It opens' }, { action: '', expected: '' }, { action: 'Close', expected: '' }])).toBe('Press Pay => It opens\nClose');
  });
});

describe('Test cases', () => {
  it('lists them, of one project when chosen, and adds one', async () => {
    const api = mockApi({
      ...PROJECTS, ...STAFF, [`GET ${M('cases')}`]: page([caseRecord]), [PAGE]: casePage(),
      [`POST ${M('cases')}`]: { status: 422, body: { error: 'Check the form.', fields: { steps: 'Step 1 does not say what to do.', assignee: 'Not a colleague.' } } },
    });
    open('/o/acme/cases?project=p1');
    expect(await screen.findByText('Pay with a card')).toBeInTheDocument();
    expect(api.to(`GET ${M('cases')}`)[0]?.query.get('f.project')).toBe('p1');
    await userEvent.click(screen.getByRole('button', { name: 'New test case' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save case' }));
    expect(await within(dialog).findByText('Title is required')).toBeInTheDocument();
    expect(api.to(`POST ${M('cases')}`)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText(/^Title/), 'Pay with a card');
    await userEvent.type(within(dialog).getByLabelText('What should happen'), 'The receipt opens');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save case' }));
    expect(await within(dialog).findByText('Say what to do.')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('What should happen'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save case' }));
    expect(await within(dialog).findByText('Step 1 does not say what to do.')).toBeInTheDocument();
    expect(within(dialog).getByText('Not a colleague.')).toBeInTheDocument();
    expect(api.to(`POST ${M('cases')}`)[0]?.body).toMatchObject({ values: { steps: null } });
    await userEvent.type(within(dialog).getByLabelText('What to do'), 'Press Pay');
    await userEvent.type(within(dialog).getByLabelText('What should happen'), 'The receipt opens');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add step' }));
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Assignee (optional)' }));
    await userEvent.click(await screen.findByRole('option', { name: /Ravi/ }));
    api.set(`POST ${M('cases')}`, caseRecord);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save case' }));
    expect(await screen.findByRole('heading', { name: 'Pay with a card', level: 1 })).toBeInTheDocument();
    expect((api.to(`POST ${M('cases')}`)[1]?.body as { values: object }).values).toMatchObject({
      title: 'Pay with a card', project: 'p1', steps: 'Press Pay => The receipt opens', assignee: 'ravi@acme.com', stage: 'to-write', tags: null, retired: false,
    });
  });

  it('closes the form, clears an assignee, and opens a case from the table', async () => {
    mockApi({ ...PROJECTS, ...STAFF, [`GET ${M('cases')}`]: page([caseRecord]), [PAGE]: casePage() });
    open();
    await userEvent.click(screen.getByRole('button', { name: 'New test case' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Planning' }));
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Assignee (optional)' }));
    await userEvent.click(await screen.findByRole('option', { name: /Ravi/ }));
    await userEvent.click(within(dialog).getByLabelText('Clear'));
    expect(within(dialog).getByRole('combobox', { name: 'Assignee (optional)' })).toHaveValue('');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByText('Pay with a card'));
    expect(await screen.findByText('Before you start')).toBeInTheDocument();
  });

  describe('on the board', () => {
    const path = '/o/acme/cases?selectedtab=board';
    const column = (name: string) => screen.getByRole('region', { name });

    it('moves a card by dragging it', async () => {
      const api = mockApi({ ...PROJECTS, [BOARD]: board, [`PUT ${M('cases')}/c2`]: bare });
      open(path);
      const card = await screen.findByRole('article', { name: 'Open the shop' });
      // Nothing is dragged yet: the column takes no drop.
      const idle = createEvent.dragOver(column('Ready: 1'));
      fireEvent(column('Ready: 1'), idle);
      expect(idle.defaultPrevented).toBe(false);
      fireEvent.drop(column('Ready: 1'));
      fireEvent.dragStart(card);
      fireEvent.dragEnd(card);
      fireEvent.dragStart(card);
      const over = createEvent.dragOver(column('Ready: 1'));
      fireEvent(column('Ready: 1'), over);
      expect(over.defaultPrevented).toBe(true);
      fireEvent.drop(column('Ready: 1'));
      expect(await screen.findByText('Moved.')).toBeInTheDocument();
      expect(api.to(`PUT ${M('cases')}/c2`)).toHaveLength(1);
      expect(api.to(`PUT ${M('cases')}/c2`)[0]?.body).toEqual({ version: 1, values: { ...bare.values, stage: 'ready' } });
      await waitFor(() => expect(api.to(BOARD)).toHaveLength(2));
      // Back where it was: nothing to save.
      fireEvent.dragStart(screen.getByRole('article', { name: 'Open the shop' }));
      fireEvent.drop(column('To write: 12'));
      expect(api.to(`PUT ${M('cases')}/c2`)).toHaveLength(1);
    });

    it('moves a card with its select, says when that fails, searches and opens one', async () => {
      const api = mockApi({ ...PROJECTS, [BOARD]: board, [`PUT ${ONE}`]: { status: 409, body: { error: 'Someone else changed it.' } }, [PAGE]: casePage() });
      open(path);
      const card = await screen.findByRole('article', { name: 'Pay with a card' });
      expect(screen.getByText('11 more: use the table to see all.')).toBeInTheDocument();
      fireEvent.mouseDown(within(card).getByRole('combobox', { name: 'Move to' }));
      await userEvent.click(await screen.findByRole('option', { name: 'To write' }));
      expect(await screen.findByText('Someone else changed it.')).toBeInTheDocument();
      await userEvent.type(screen.getByLabelText('Search'), 'pay');
      fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Priority' }));
      await userEvent.click(await screen.findByRole('option', { name: 'High' }));
      await waitFor(() => expect(Object.fromEntries(api.to(BOARD).at(-1)!.query)).toEqual({ q: 'pay', 'f.priority': 'high', 'f.retired': 'false' }));
      await userEvent.click(screen.getByRole('button', { name: 'Pay with a card' }));
      expect(await screen.findByText('Before you start')).toBeInTheDocument();
    });

    it('narrows by app and environment, and marks what is late', async () => {
      const api = mockApi({ ...PROJECTS, [BOARD]: board });
      open(path);
      expect(within(await screen.findByRole('article', { name: 'Pay with a card' })).getByText('Late')).toBeInTheDocument();
      expect(within(screen.getByRole('article', { name: 'Open the shop' })).queryByText(/Due/)).not.toBeInTheDocument();
      for (const [name, option] of [['App or area', 'Website'], ['Environment', 'Staging']]) {
        fireEvent.mouseDown(screen.getByRole('combobox', { name }));
        await userEvent.click(await screen.findByRole('option', { name: option }));
      }
      await waitFor(() => expect(Object.fromEntries(api.to(BOARD).at(-1)!.query)).toEqual({ 'f.area': 'website', 'f.environment': 'staging', 'f.retired': 'false' }));
    });

    it('asks before a full column takes one more card', async () => {
      const limits = { ...settings, settings: { ...settings.settings, columnLimits: { ready: 1, 'to-write': 10 } } };
      const api = mockApi({ ...PROJECTS, [BOARD]: board, [`GET ${API}/tests-settings`]: limits, [`PUT ${M('cases')}/c2`]: bare });
      open(path);
      const card = await screen.findByRole('article', { name: 'Open the shop' });
      expect(await screen.findByText('1 of 1')).toBeInTheDocument();
      expect(screen.getByText('12 of 10')).toBeInTheDocument();
      const move = async (answer: string) => {
        fireEvent.mouseDown(within(card).getByRole('combobox', { name: 'Move to' }));
        await userEvent.click(await screen.findByRole('option', { name: 'Ready' }));
        const dialog = await screen.findByRole('dialog', { name: 'Ready is full' });
        await userEvent.click(within(dialog).getByRole('button', { name: answer }));
        await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      };
      await move('Cancel');
      expect(api.to(`PUT ${M('cases')}/c2`)).toHaveLength(0);
      await move('Move anyway');
      await waitFor(() => expect(api.to(`PUT ${M('cases')}/c2`)).toHaveLength(1));
    });

    it('shows a column that has room with its limit', async () => {
      mockApi({ ...PROJECTS, [BOARD]: board, [`GET ${API}/tests-settings`]: { ...settings, settings: { ...settings.settings, columnLimits: { ready: 5 } } } });
      open(path);
      expect(await screen.findByText('1 of 5')).toBeInTheDocument();
    });

    it('says when the board cannot be read', async () => {
      mockApi({ ...PROJECTS, [BOARD]: { status: 500, body: { error: 'No board now.' } } });
      open(path);
      expect(await screen.findByText('No board now.')).toBeInTheDocument();
    });
  });
});

describe('One test case', () => {
  const path = (tab = 'steps') => `/o/acme/cases?case=c1&selectedtab=${tab}`;

  it('shows its steps, details, automated test and bugs', async () => {
    mockApi({ [PAGE]: casePage() });
    open(path());
    expect(await screen.findByText('The receipt opens')).toBeInTheDocument();
    expect(screen.getByText('Shop · Checkout')).toBeInTheDocument();
    for (const text of ['Ready', 'High', 'Smoke', 'Retired', 'Website', 'Staging', '#checkout', 'pays with a card']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'cart.png' })).toHaveAttribute('href', `${API}/files/f1`);
    expect(screen.getByText('Pictures and files (1 of 10)')).toBeInTheDocument();
    expect(within(screen.getByRole('list', { name: 'Pictures and files' })).getByRole('link', { name: 'cart.png' }).querySelector('img')).toHaveAttribute('src', `${API}/files/f1`);
    expect(screen.getByRole('link', { name: 'https://tickets.example.com/9' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Tax is wrong' })).toBeInTheDocument();
  });

  it('shows pictures in a gallery, recordings that play and other files by name', async () => {
    const files = [
      { id: 'f1', name: 'cart.png', mime: 'image/png', size: 10 }, { id: 'f2', name: 'run.mp4', mime: 'video/mp4', size: 99 }, { id: 'f3', name: 'notes.pdf', mime: 'application/pdf', size: 5 },
    ];
    mockApi({ [PAGE]: casePage({ case: record({ title: 'Pay', attachments: files }, { id: 'c1', version: 4 }) }) });
    open(path());
    const gallery = await screen.findByRole('list', { name: 'Pictures and files' });
    expect(screen.getByText('Pictures and files (3 of 10)')).toBeInTheDocument();
    expect(within(gallery).getByLabelText('run.mp4')).toHaveAttribute('src', `${API}/files/f2`);
    expect(within(gallery).getByRole('link', { name: 'notes.pdf' })).toHaveAttribute('href', `${API}/files/f3`);
    expect(within(gallery).getAllByRole('listitem')).toHaveLength(3);
  });

  it('says when nothing is attached', async () => {
    mockApi({ [PAGE]: casePage({ case: record({ title: 'Bare' }, { id: 'c1', version: 4 }) }) });
    open(path());
    expect(await screen.findByText(/Nothing attached/)).toBeInTheDocument();
    expect(screen.getByText('Pictures and files (0 of 10)')).toBeInTheDocument();
  });

  it('says what a bare case lacks', async () => {
    const empty = casePage({ case: record({ title: 'Bare', automatedBy: 'x' }, { id: 'c1' }), steps: [], history: [], bugs: [], automated: null, comments: [] });
    mockApi({ [PAGE]: empty });
    open(path());
    expect(await screen.findByText('No steps yet. Edit the case to add them.')).toBeInTheDocument();
    expect(screen.getByText('No run has a test of this name yet.')).toBeInTheDocument();
    expect(screen.getByText('No bugs.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /History/ }));
    expect(await screen.findByText(/Nobody has run this case yet/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Comments/ }));
    expect(await screen.findByText('No comments yet.')).toBeInTheDocument();
  });

  it('shows what happened in each run', async () => {
    mockApi({ [PAGE]: casePage() });
    open(path('history'));
    expect(await screen.findByRole('link', { name: 'Release 5' })).toHaveAttribute('href', '/o/acme/manual-runs?run=m1');
    expect(screen.getByRole('link', { name: 'A deleted run' })).toBeInTheDocument();
    expect(screen.getByText('No receipt')).toBeInTheDocument();
  });

  it('tells who changed what', async () => {
    const CHANGES = `GET ${API}/cases/c1/changes`;
    const api = mockApi({ [PAGE]: casePage(), [CHANGES]: { status: 500, body: { error: 'Try later.' } } });
    open(path('changes'));
    expect(await screen.findByText('Try later.')).toBeInTheDocument();
    const change = { at: '2026-12-10T10:00:00Z', by: 'asha@acme.com' };
    api.set(CHANGES, {
      items: [
        { ...change, id: '3', what: 'merged', changes: [{ field: 'Suite', from: 'Checkout', to: '' }, { field: 'Steps', from: '', to: 'Press Pay' }] },
        { ...change, id: '2', what: 'updated', changes: [] },
        { ...change, id: '1', what: 'created', changes: [{ field: 'Title', from: null, to: 'Pay' }] },
      ],
    });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    const [last, , first] = within(await screen.findByRole('list', { name: 'Changes' })).getAllByRole('listitem');
    expect(within(last!).getByText('asha@acme.com changed it')).toBeInTheDocument();
    expect(within(last!).getAllByText('Empty')).toHaveLength(2);
    expect(within(first!).getByText('asha@acme.com wrote this case')).toBeInTheDocument();
  });

  it('says when no change was noted', async () => {
    mockApi({ [PAGE]: casePage(), [`GET ${API}/cases/c1/changes`]: { items: [] } });
    open(path('changes'));
    expect(await screen.findByText(/No change was noted yet/)).toBeInTheDocument();
  });

  it('takes comments, and lets a person delete their own', async () => {
    const api = mockApi({ [PAGE]: casePage(), [`POST ${API}/cases/c1/comments`]: { id: 'n3' }, [`DELETE ${API}/cases/c1/comments/n1`]: { deleted: true } });
    open(path('comments'));
    expect(within(await screen.findByRole('article', { name: 'Comment by ravi@acme.com' })).queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Comment'), 'Works on phones');
    await userEvent.click(screen.getByRole('button', { name: 'Add comment' }));
    expect(await screen.findByText('Comment added.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/cases/c1/comments`)[0]?.body).toEqual({ body: 'Works on phones' });
    expect(screen.getByLabelText('Comment')).toHaveValue('');
    await userEvent.click(within(screen.getByRole('article', { name: 'Comment by asha@acme.com' })).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${API}/cases/c1/comments/n1`)).toHaveLength(1));
    await waitFor(() => expect(api.to(PAGE)).toHaveLength(3));
  });

  it('lets the writer of a comment change it, and nobody else', async () => {
    const CHANGE = `PUT ${API}/cases/c1/comments/n1`;
    const api = mockApi({ [PAGE]: casePage(), [CHANGE]: { id: 'n1' } });
    open(path('comments'), owner);
    const mine = await screen.findByRole('article', { name: 'Comment by asha@acme.com' });
    const theirs = screen.getByRole('article', { name: 'Comment by ravi@acme.com' });
    expect(theirs).toHaveTextContent('edited');
    expect(within(theirs).queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
    await userEvent.click(within(mine).getByRole('button', { name: 'Edit' }));
    await userEvent.click(within(mine).getByRole('button', { name: 'Cancel' }));
    expect(within(mine).queryByLabelText('Your comment')).not.toBeInTheDocument();
    await userEvent.click(within(mine).getByRole('button', { name: 'Edit' }));
    await userEvent.type(within(mine).getByLabelText('Your comment'), ', and a new one');
    await userEvent.click(within(mine).getByRole('button', { name: 'Save comment' }));
    expect(await screen.findByText('Comment changed.')).toBeInTheDocument();
    expect(api.to(CHANGE)[0]?.body).toEqual({ body: 'Try with a saved card too, and a new one' });
    await waitFor(() => expect(within(mine).queryByLabelText('Your comment')).not.toBeInTheDocument());
  });

  it('is edited with its steps', async () => {
    const api = mockApi({ ...STAFF, [PAGE]: casePage(), [`PUT ${ONE}`]: caseRecord });
    open(path(), owner);
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog');
    const second = within(dialog).getByRole('group', { name: 'Step 2' });
    await userEvent.type(within(second).getByLabelText('What should happen'), 'The cart is empty');
    await userEvent.clear(within(dialog).getByLabelText(/Minutes to run/));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save case' }));
    expect(await screen.findByText('Test case saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${ONE}`)[0]?.body).toMatchObject({ version: 4, values: { steps: 'Press Pay => The receipt opens\nClose it => The cart is empty', estimateMinutes: null } });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('is deleted after asking why, and its files go with it', async () => {
    const DELETE = `POST ${API}/cases/c1/delete`;
    const api = mockApi({ ...PROJECTS, [PAGE]: casePage(), [DELETE]: { deleted: true, reason: 'Duplicate', filesRemoved: ['cart.png'], filesKept: ['shared.png'] }, [`GET ${M('cases')}`]: page([]) });
    open(path());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/Its file is deleted with it, unless another case or bug also holds it/)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(api.to(DELETE)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete case' }));
    expect(await screen.findByText('Say why in a few words.')).toBeInTheDocument();
    expect(api.to(DELETE)).toHaveLength(0);
    await userEvent.type(screen.getByLabelText('Why is it deleted?'), ' Duplicate ');
    await userEvent.click(screen.getByRole('button', { name: 'Delete case' }));
    expect(await screen.findByText('No test cases here yet.')).toBeInTheDocument();
    expect(api.to(DELETE)[0]?.body).toEqual({ reason: 'Duplicate', version: 4 });
    expect(screen.getByText('Test case deleted. 1 file went with it. A file another case or bug also holds stayed.')).toBeInTheDocument();
  });

  it('warns about every file a case holds, and about none when it has none', async () => {
    const files = [{ id: 'f1', name: 'a.png', mime: 'image/png', size: 1 }, { id: 'f2', name: 'b.png', mime: 'image/png', size: 1 }];
    mockApi({ [PAGE]: casePage({ case: record({ title: 'Pay', attachments: files }, { id: 'c1', version: 4 }) }) });
    open(path());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    expect(within(await screen.findByRole('dialog')).getByText(/Its 2 files are deleted with it, unless another case or bug also holds them/)).toBeInTheDocument();
  });

  it('counts several files that went and several that stayed', async () => {
    const DELETE = `POST ${API}/cases/c1/delete`;
    mockApi({ ...PROJECTS, [PAGE]: casePage(), [DELETE]: { deleted: true, reason: 'Gone', filesRemoved: ['a.png', 'b.png'], filesKept: ['c.png', 'd.png'] }, [`GET ${M('cases')}`]: page([]) });
    open(path());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Why is it deleted?'), 'Gone');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete case' }));
    expect(await screen.findByText('Test case deleted. 2 files went with it. Files another case or bug also holds stayed.')).toBeInTheDocument();
  });

  it('deletes a case without files without talking about them', async () => {
    const DELETE = `POST ${API}/cases/c1/delete`;
    mockApi({ ...PROJECTS, [PAGE]: casePage({ case: record({ title: 'Bare' }, { id: 'c1', version: 4 }) }), [DELETE]: { deleted: true, reason: 'Gone', filesRemoved: [], filesKept: [] }, [`GET ${M('cases')}`]: page([]) });
    open(path());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).queryByText(/deleted with it/)).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Why is it deleted?'), 'Gone');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete case' }));
    expect(await screen.findByText('Test case deleted.')).toBeInTheDocument();
  });

  it('says when it cannot be read', async () => {
    mockApi({ [PAGE]: { status: 404, body: { error: 'This case is gone.' } } });
    open(path());
    expect(await screen.findByText('This case is gone.')).toBeInTheDocument();
  });
});
