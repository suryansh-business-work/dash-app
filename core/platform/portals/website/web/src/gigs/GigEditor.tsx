/** The form of one gig. */
import { FormAutocomplete, FormDate, FormDialog, FormMoney, FormNumber, FormSelect, FormText, notifySuccess, useSchemaForm, useWatch, MoreFields, t } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { post, put, type Rec } from '../api.ts';
import { choices, Row, saving, useSite } from '../common.tsx';
import { BUDGET_PER, gigForm, gigSchema, type Category } from './model.ts';

export function GigEditor({ gig, categories, onClose, onSaved }: Readonly<{ gig: Rec | null; categories: readonly Category[]; onClose: () => void; onSaved: () => void }>) {
  const { org } = useSite();
  const first = gigForm(gig);
  const rolesOf = (id: string) => categories.find((c) => c.id === id)?.roles ?? [];
  const form = useSchemaForm(gigSchema(rolesOf), {
    defaultValues: first,
    onSubmit: async (values) => {
      const work = gig ? put(org, `gigs/${gig.id}`, { values, version: gig.version }) : post(org, 'gigs', { values });
      await saving(work, 'Someone else changed this gig. Close it and open it again to see their changes.');
      notifySuccess(gig ? 'Gig saved' : 'The gig is on the board');
      onSaved();
    },
  });
  const category = useWatch({ control: form.control, name: 'category' });
  // What it had stays in the lists after someone switched it off.
  const kinds = categories.filter((c) => c.active || c.id === first.category).map((c) => ({ value: c.id, label: c.name }));
  const roles = [...new Set([...rolesOf(category), ...(category === first.category ? first.roles : [])])];
  return (
    <FormDialog title={gig ? 'Edit gig' : 'New gig'} description="Everyone can read this on the board. Leave phone numbers, emails and links out." maxWidth="md" form={form} onClose={onClose}>
      <FormText name="title" label="What is the work?" required autoFocus />
      <Row>
        <FormSelect name="category" label="Category" required options={kinds} onChange={() => form.setValue('roles', [])} />
        <FormAutocomplete name="roles" label="Roles" required={roles.length > 0} multiple options={roles.map((r) => ({ value: r, label: r }))} hint={category && !roles.length ? 'This category has no roles' : undefined} />
      </Row>
      <Row>
        <FormText name="city" label="City" required />
        <FormNumber name="openings" label="How many people do you need?" required />
      </Row>
      <MoreFields title={t('Details')}>
        <FormText name="description" label="More about it" multiline minRows={4} />
      </MoreFields>
      <MoreFields title={t('Dates')} defaultExpanded={Boolean(first.workStart || first.workEnd)}>
        <Row>
          <FormDate name="workStart" label="First day of work" />
          <FormDate name="workEnd" label="Last day of work" hint="After this day the gig leaves the board" />
        </Row>
      </MoreFields>
      <MoreFields title={t('Place')}>
        <Stack spacing={2.5}>
          <FormText name="area" label="Area" hint="A part of the city" />
          <FormText name="place" label="Place" hint="A venue or address everyone may read" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Money')}>
        <Row>
          <FormMoney name="budget" label="Budget" hint="Leave it empty to agree on it later" />
          <FormSelect name="budgetPer" label="The budget is for" options={choices(BUDGET_PER)} />
        </Row>
      </MoreFields>
    </FormDialog>
  );
}
