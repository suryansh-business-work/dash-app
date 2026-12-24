import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Form, FormSubmit } from '../forms/Form.tsx';
import { FormNumber } from '../forms/FormFields.tsx';
import { useSchemaForm } from '../forms/useSchemaForm.ts';
import { click, mockApi, refused, renderPage, sessionAs, type } from '../testing.tsx';
import { rules, y } from '../yup.ts';
import { RulesPage, type RulesFormProps } from './RulesPage.tsx';

type Rules = { most: number; on: boolean; savedAt: string; savedBy: string };
const schema = y.object({ most: rules.whole(1, 9), on: y.boolean().required() });
const API = '/api/o/acme/crm/settings';
const kept: Rules = { most: 2, on: true, savedAt: '', savedBy: '' };

function Edit({ typed, save, boss }: RulesFormProps<Rules>) {
  const form = useSchemaForm(schema, { defaultValues: typed, onSubmit: save });
  return <Form form={form} label="Rules"><FormNumber name="most" label="Most" /><FormSubmit disabled={!boss} /></Form>;
}
const page = <RulesPage title="Rules" card="How it works" form={Edit} />;

describe('the page of a portal’s rules', () => {
  it('saves what an owner sets, and says who did', async () => {
    const api = mockApi({ [`GET ${API}`]: kept, [`PUT ${API}`]: refused('Not now.') });
    renderPage(page);
    await screen.findByText('How it works');
    expect(screen.queryByText(/^Last saved/)).not.toBeInTheDocument();
    type('Most', '3');
    await click('Save');
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    api.set(`PUT ${API}`, {});
    api.set(`GET ${API}`, { ...kept, most: 3, savedAt: '2026-12-24T10:00:00Z', savedBy: 'ida@acme.com' });
    await click('Save');
    expect(await screen.findByText(/^Last saved .* by ida@acme\.com\.$/)).toBeInTheDocument();
    expect(api.to(`PUT ${API}`).at(-1)!.body).toEqual({ most: 3, on: true });
  });

  it('only shows them to a member', async () => {
    mockApi({ [`GET ${API}`]: kept });
    renderPage(page, { session: sessionAs('crm', 'member') });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled());
    expect(screen.getByText('Only owners and admins change these.')).toBeInTheDocument();
  });
});
