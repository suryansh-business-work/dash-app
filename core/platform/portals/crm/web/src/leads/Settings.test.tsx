import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { CustomField, Stage } from '../api.ts';
import { CustomFields, moved, optionsOf, slug } from '../CustomFields.tsx';
import { CRM, definition, member, owner, pick, stages, stagesAnswer as answerOf } from '../fixtures.ts';
import { LeadStages, withOutcome } from '../LeadStages.tsx';
import { listIssues, removedWithLeads } from '../schemas.ts';

vi.setConfig({ testTimeout: 30_000 });

const failed = { status: 500, body: { error: 'Something went wrong on our side. Try again.' } };
const stagesAnswer = (canManage: boolean, counts: Record<string, number> = { new: 2, contacted: 3 }) => answerOf({ counts, canManage });

async function pickNth(label: string, index: number, option: string) {
  await userEvent.click(screen.getAllByRole('combobox', { name: label })[index]!);
  await userEvent.click(await screen.findByRole('option', { name: option }));
}

describe('Lead stages rules', () => {
  it('finds removed stages that still hold leads', () => {
    expect(removedWithLeads(stages, stages.filter((s) => s.key !== 'contacted'), { contacted: 3, qualified: 0 }).map((s) => s.key)).toEqual(['contacted']);
    expect(removedWithLeads(stages, stages.filter((s) => s.key !== 'qualified'), { contacted: 3 })).toEqual([]);
  });

  it('closes a stage on the sales half at 100 or 0 percent', () => {
    expect(withOutcome({ ...stages[0]!, probability: 30, targetDays: 4 }, 'won')).toMatchObject({ outcome: 'won', phase: 'sales', probability: 100, targetDays: null });
    expect(withOutcome(stages[0]!, 'lost')).toMatchObject({ probability: 0 });
    expect(withOutcome(stages[3]!, 'open')).toMatchObject({ outcome: 'open' });
  });

  it('lists the whole-list problems the server refuses', () => {
    expect(listIssues(stages)).toEqual([]);
    const won = stages[3]!;
    expect(listIssues([won])).toEqual(['A pipeline needs at least 2 stages.', 'At least one stage must be an open (working) stage.']);
    expect(listIssues([stages[0]!, stages[1]!])).toEqual(['Exactly one stage must be the Won stage.']);
    expect(listIssues([won, stages[0]!])).toEqual(['Won and Lost stages must come after every open stage.']);
    expect(listIssues(Array.from({ length: 21 }, (_, i) => ({ ...stages[0]!, name: `S${i}` })))).toContain('A pipeline can have at most 20 stages.');
  });
});

describe('Lead stages page', () => {
  it('is read-only for members', async () => {
    mockApi({ [`GET ${CRM}/settings/stages`]: stagesAnswer(false) });
    renderPage(<LeadStages title="Lead stages" />, { session: member, definition });
    expect(await screen.findByText('Only owners and admins can change the stages.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save stages' })).not.toBeInTheDocument();
    expect(screen.getAllByLabelText('Name')[0]).toBeDisabled();
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${CRM}/settings/stages`]: failed });
    renderPage(<LeadStages title="Lead stages" />, { session: owner, definition });
    expect(await screen.findByText('Something went wrong on our side. Try again.')).toBeInTheDocument();
  });

  it('asks where the leads of a removed stage go, then saves with the move', async () => {
    const api = mockApi({ [`GET ${CRM}/settings/stages`]: stagesAnswer(true), [`PUT ${CRM}/settings/stages`]: { ...stagesAnswer(true), moved: 3 } });
    renderPage(<LeadStages title="Lead stages" />, { session: owner, definition });
    await userEvent.click((await screen.findAllByRole('button', { name: 'Remove' }))[1]!);
    await userEvent.click(screen.getByRole('button', { name: 'Save stages' }));
    expect(await screen.findByText('Pick where the 3 leads in “Contacted” go.')).toBeInTheDocument();
    expect(api.to(`PUT ${CRM}/settings/stages`)).toHaveLength(0);
    await pick('3 leads in “Contacted” move to', 'Qualified');
    await userEvent.click(screen.getByRole('button', { name: 'Save stages' }));
    expect(await screen.findByText('Saved. 3 leads moved.')).toBeInTheDocument();
    const body = api.to(`PUT ${CRM}/settings/stages`)[0]?.body as { stages: Array<{ key: string }>; revision: number; reassign: Record<string, string> };
    expect(body.stages.map((s) => s.key)).toEqual(['new', 'qualified', 'converted', 'lost']);
    expect(body.revision).toBe(4);
    expect(body.reassign).toEqual({ contacted: 'qualified' });
  });

  it('shows live issues, keeps Save off until they are fixed, and discards edits', async () => {
    mockApi({ [`GET ${CRM}/settings/stages`]: stagesAnswer(true, {}) });
    renderPage(<LeadStages title="Lead stages" />, { session: owner, definition });
    const names = await screen.findAllByLabelText('Name');
    expect(screen.getByRole('button', { name: 'Discard' })).toBeDisabled();
    await userEvent.clear(names[1]!);
    await userEvent.type(names[1]!, 'new');
    expect(await screen.findByText('Two stages cannot share a name')).toBeInTheDocument();
    expect(screen.getByText('Check the highlighted stages.')).toBeInTheDocument();
    await userEvent.click(screen.getAllByRole('button', { name: 'Remove' })[3]!);
    expect(screen.getByText('Exactly one stage must be the Won stage.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save stages' })).toBeDisabled();
    await userEvent.clear(screen.getAllByLabelText('Name')[0]!);
    expect(await screen.findByText('Give the stage a name')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Discard' }));
    expect(screen.queryByText('Fix these before saving')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save stages' })).toBeEnabled();
  });

  it('orders, edits and adds open and lost stages, then saves them', async () => {
    const answer = stagesAnswer(true, { new: 2 });
    const api = mockApi({ [`GET ${CRM}/settings/stages`]: answer, [`PUT ${CRM}/settings/stages`]: { ...answer, moved: 0 } });
    renderPage(<LeadStages title="Lead stages" />, { session: owner, definition });
    expect(await screen.findByRole('button', { name: 'Move New up' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Move Lost down' })).toBeDisabled();
    expect(screen.getByText('2 leads')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Move New down' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add stage' }));
    // A new open stage goes before the closed ones.
    await userEvent.type(screen.getAllByLabelText('Name')[3]!, 'Demo');
    await pickNth('Phase', 3, 'Marketing');
    await pickNth('Colour', 3, 'success');
    await userEvent.type(screen.getAllByLabelText('Win probability %')[3]!, '50');
    await userEvent.type(screen.getAllByLabelText('Target days')[3]!, '7');
    await userEvent.type(screen.getAllByLabelText('Description')[3]!, 'Shown the product');
    await userEvent.type(screen.getAllByLabelText('To move on (exit criteria)')[3]!, 'Booked a call');
    await userEvent.click(screen.getByRole('button', { name: 'Add lost stage' }));
    await userEvent.type(screen.getAllByLabelText('Name')[6]!, 'No budget');
    expect(screen.getAllByLabelText('Win probability %')[6]).toBeDisabled();
    expect(screen.getAllByLabelText('Win probability %')[6]).toHaveValue(0);
    await pickNth('Outcome', 6, 'Open');
    expect(screen.getByText('Won and Lost stages must come after every open stage.')).toBeInTheDocument();
    await pickNth('Outcome', 6, 'Lost');
    await userEvent.click(screen.getByRole('button', { name: 'Save stages' }));
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    const body = api.to(`PUT ${CRM}/settings/stages`)[0]?.body as { stages: Stage[] };
    expect(body.stages.map((s) => s.key)).toEqual(['contacted', 'new', 'qualified', '', 'converted', 'lost', '']);
    expect(body.stages[3]).toEqual({ key: '', name: 'Demo', description: 'Shown the product', exitCriteria: 'Booked a call', tone: 'success', phase: 'marketing', outcome: 'open', probability: 50, targetDays: 7 });
    expect(body.stages[6]).toMatchObject({ name: 'No budget', outcome: 'lost', phase: 'sales', probability: 0, targetDays: null });
  });

  it('shows why saving failed', async () => {
    const api = mockApi({ [`GET ${CRM}/settings/stages`]: stagesAnswer(true, {}), [`PUT ${CRM}/settings/stages`]: { status: 409, body: { error: 'Someone else changed the stages.' } } });
    renderPage(<LeadStages title="Lead stages" />, { session: owner, definition });
    // The button stays disabled until the stages load; a slow machine can find it before then.
    const save = await screen.findByRole('button', { name: 'Save stages' }, { timeout: 5000 });
    await waitFor(() => expect(save).toBeEnabled(), { timeout: 5000 });
    await userEvent.click(save);
    expect(await screen.findByText('Someone else changed the stages.')).toBeInTheDocument();
    api.set(`PUT ${CRM}/settings/stages`, () => {
      throw 'offline';
    });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Save stages' })).toBeEnabled(), { timeout: 5000 });
    await userEvent.click(screen.getByRole('button', { name: 'Save stages' }));
    expect(await screen.findByText('Something went wrong')).toBeInTheDocument();
  });

  it('asks the AI for stages and applies them without saving', async () => {
    const suggestion = { stages: [{ ...stages[0]!, name: 'Spotted' }, { ...stages[3]!, key: 'converted' }], reason: 'Short and simple.' };
    const api = mockApi({ [`GET ${CRM}/settings/stages`]: stagesAnswer(true, {}), [`POST ${CRM}/settings/stages/suggest`]: suggestion });
    renderPage(<LeadStages title="Lead stages" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Suggest stages' }));
    const dialog = screen.getByRole('dialog', { name: 'Suggest stages' });
    await userEvent.click(within(dialog).getByLabelText('Goal (optional)'));
    await userEvent.paste('x'.repeat(601));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Suggest' }));
    expect(await within(dialog).findByText('Keep the goal under 600 characters')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Goal (optional)'));
    await userEvent.type(within(dialog).getByLabelText('Goal (optional)'), 'Win cafes');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Suggest' }));
    expect(await within(dialog).findByText('Short and simple.')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/settings/stages/suggest`)[0]?.body).toEqual({ leadType: '', goal: 'Win cafes' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Apply' }));
    await waitFor(() => expect(screen.getAllByLabelText('Name')).toHaveLength(2));
    expect(screen.getByDisplayValue('Spotted')).toBeInTheDocument();
    expect(api.to(`PUT ${CRM}/settings/stages`)).toHaveLength(0);
  });

  it('shows why the suggestion failed', async () => {
    mockApi({ [`GET ${CRM}/settings/stages`]: stagesAnswer(true, {}), [`POST ${CRM}/settings/stages/suggest`]: { status: 502, body: { error: 'The AI answer was not in the expected format. Try again.' } } });
    renderPage(<LeadStages title="Lead stages" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Suggest stages' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Suggest' }));
    expect(await screen.findByText('The AI answer was not in the expected format. Try again.')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('Dynamic fields page', () => {
  const leadTypes = [{ value: 'business', label: 'Business' }, { value: 'creator', label: 'Creator' }];
  const field = (over: Partial<CustomField>): CustomField => ({
    key: 'x', label: 'X', kind: 'text', options: [], optionList: '', multi: false, placeholder: '', defaultValue: '', hint: '', leadTypes: [], required: false, active: true, ...over,
  });
  const fields = [
    field({ key: 'seats', label: 'Seats', kind: 'number', required: true, hint: 'Indoor seats', leadTypes: ['business', 'gone'], active: false }),
    field({ key: 'vibe', label: 'Vibe', kind: 'select', multi: true, options: [{ value: 'calm-1', label: 'Calm' }] }),
  ];
  const answer = (canManage: boolean, list = fields) => ({ fields: list, revision: 2, leadTypes, canManage });

  it('turns option lines into options and moves rows', () => {
    expect(optionsOf('Calm\n\n Loud Music ', [{ value: 'calm-1', label: 'Calm' }])).toEqual([{ value: 'calm-1', label: 'Calm' }, { value: 'loud-music', label: 'Loud Music' }]);
    expect(slug(' Loud  Music! ')).toBe('loud-music');
    expect(moved(['a', 'b', 'c'], 0, 2)).toEqual(['b', 'c', 'a']);
  });

  it('lets only owners change fields', async () => {
    mockApi({ [`GET ${CRM}/settings/fields`]: answer(false, []) });
    renderPage(<CustomFields title="Dynamic fields" />, { session: member, definition });
    expect(await screen.findByText('No dynamic fields yet.')).toBeInTheDocument();
    expect(screen.getByText('Only owners and admins can change dynamic fields.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add field' })).not.toBeInTheDocument();
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${CRM}/settings/fields`]: failed });
    renderPage(<CustomFields title="Dynamic fields" />, { session: owner, definition });
    expect(await screen.findByText('Something went wrong on our side. Try again.')).toBeInTheDocument();
  });

  it('lists fields with chips, switches one off at once, reorders and deletes after asking', async () => {
    const api = mockApi({
      [`GET ${CRM}/settings/fields`]: answer(true),
      [`PUT ${CRM}/settings/fields/vibe`]: { field: fields[1], revision: 3 },
      [`POST ${CRM}/settings/fields/reorder`]: { fields: [fields[1], fields[0]], revision: 4 },
      [`DELETE ${CRM}/settings/fields/seats`]: { status: 204 },
    });
    renderPage(<CustomFields title="Dynamic fields" />, { session: owner, definition });
    const table = await screen.findByRole('table', { name: 'Dynamic fields' });
    const rows = within(table).getAllByRole('row');
    expect(within(rows[1]!).getByText('required')).toBeInTheDocument();
    expect(within(rows[1]!).getByText('Indoor seats')).toBeInTheDocument();
    expect(within(table).queryByText('Applies to')).not.toBeInTheDocument();
    expect(within(rows[2]!).getByText('multi')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Vibe active'));
    await waitFor(() => expect(api.to(`PUT ${CRM}/settings/fields/vibe`)).toHaveLength(1));
    expect(api.to(`PUT ${CRM}/settings/fields/vibe`)[0]?.body).toMatchObject({ key: 'vibe', active: false });
    expect(await screen.findByText('Field switched off')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Move Vibe up' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/settings/fields/reorder`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/settings/fields/reorder`)[0]?.body).toEqual({ keys: ['vibe', 'seats'] });
    await userEvent.click(within(rows[1]!).getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${CRM}/settings/fields/seats`)).toHaveLength(1));
  });

  it('adds a select field with option rows, single or multi, for every lead type', async () => {
    const api = mockApi({ [`GET ${CRM}/settings/fields`]: answer(true, []), [`PUT ${CRM}/settings/fields/new`]: { field: fields[1], revision: 3 } });
    renderPage(<CustomFields title="Dynamic fields" />, { session: owner, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Add field' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Label'), '!!');
    await pick('Kind', 'Select', dialog);
    expect(within(dialog).queryByText('Applies to')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Label must contain letters or numbers.')).toBeInTheDocument();
    expect(within(dialog).getByText('Add at least one option for a Select field.')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Label'));
    await userEvent.type(within(dialog).getByLabelText('Label'), 'Vibe');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Multiple choices' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add option' }));
    await userEvent.type(within(dialog).getByLabelText('Option 1 label'), 'Loud Music');
    expect(within(dialog).getByLabelText('Option 1 value')).toHaveValue('loud-music');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add option' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Remove option 2' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    await userEvent.type(within(dialog).getByLabelText('Default value (optional)'), 'loud-music');
    await userEvent.click(within(dialog).getByRole('checkbox', { name: 'Required' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Field added')).toBeInTheDocument();
    expect(api.to(`PUT ${CRM}/settings/fields/new`)[0]?.body).toEqual({
      key: '', label: 'Vibe', kind: 'select', options: [{ value: 'loud-music', label: 'Loud Music' }], optionList: '', multi: true, placeholder: '', defaultValue: 'loud-music', hint: '',
      leadTypes: [], required: true, active: true,
    });
  });

  it('edits a field and shows the server errors on the form', async () => {
    mockApi({
      [`GET ${CRM}/settings/fields`]: answer(true),
      [`PUT ${CRM}/settings/fields/seats`]: { status: 422, body: { error: 'Field 1 already uses the key "vibe".', fields: { '0.label': 'Field 1 already uses the key "vibe".' } } },
    });
    renderPage(<CustomFields title="Dynamic fields" />, { session: owner, definition });
    await userEvent.click((await screen.findAllByRole('button', { name: 'Edit' }))[0]!);
    const dialog = screen.getByRole('dialog', { name: 'Edit Seats' });
    expect(within(dialog).getByText('The kind cannot change once leads may hold values.')).toBeInTheDocument();
    expect(within(dialog).getByText('Key: seats')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findAllByText('Field 1 already uses the key "vibe".')).not.toHaveLength(0);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
