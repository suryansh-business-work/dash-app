/** Gig settings: the public board, partners, contacts, and the kinds of work with their roles. */
import { Card, Form, FormRows, FormSelect, FormSubmit, FormSwitch, FormTags, FormText, notifySuccess, SectionHeader, useApi, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import { put, siteApi } from '../api.ts';
import { choices, CopyField, Loaded, Row, saving, useSite } from '../common.tsx';
import { PARTNER_POSTS, REVEAL_BY, setupSchema, type Category, type SetupAnswer } from './model.ts';

const newCategory = (): Category => ({ id: '', name: '', description: '', roles: [], active: true });

export function GigSettings({ title }: Readonly<{ title: string }>) {
  const { org } = useSite();
  const state = useApi<SetupAnswer>(siteApi(org, 'gig-setup'));
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Which work you need, who may post it, and who may look at a contact." />
      <Loaded state={state}>
        {(data) => (data.canEdit ? <Editor key={data.setup.version} answer={data} onSaved={state.reload} /> : <Alert severity="info">Only the organization’s owners and admins can change these settings.</Alert>)}
      </Loaded>
    </Stack>
  );
}

function Editor({ answer: { setup, boardUrl }, onSaved }: Readonly<{ answer: SetupAnswer; onSaved: () => void }>) {
  const { org } = useSite();
  const { version, standardConsent, ...values } = setup;
  const form = useSchemaForm(setupSchema, {
    defaultValues: values,
    onSubmit: async (next) => {
      await saving(put(org, 'gig-setup', { values: next, version }));
      notifySuccess('Settings saved.');
      onSaved();
    },
  });
  return (
    <Form form={form}>
      <Card title="Categories">
        <FormRows<Category> name="categories" label="Category" addLabel="Add a category" newRow={newCategory} reorderable max={60} rowTitle={(c, n) => c.name || `Category ${n + 1}`}>
          {(nameOf) => (
            <Stack spacing={1.5}>
              <Row>
                <FormText name={nameOf('name')} label="Name" required />
                <FormText name={nameOf('description')} label="What it is" />
              </Row>
              <FormTags name={nameOf('roles')} label="Roles" hint="Who you look for, like Photographer. Press Enter after each." />
              <FormSwitch name={nameOf('active')} label="People can pick it" />
            </Stack>
          )}
        </FormRows>
      </Card>
      <Card title="Public board">
        <Stack spacing={1.5}>
          <FormSwitch name="open" label="Show the open gigs and let freelancers join" />
          {setup.open && <CopyField label="Board link" value={boardUrl} />}
          <FormText name="intro" label="Words above the gigs" multiline minRows={2} />
          <FormText name="consent" label="What a freelancer agrees to" multiline minRows={3} placeholder={standardConsent} hint="Leave it empty for the standard text" slotProps={{ inputLabel: { shrink: true } }} />
        </Stack>
      </Card>
      <Card title="Who may do what">
        <Stack spacing={2}>
          <FormSelect name="partnerPosts" label="May partners post gigs?" options={choices(PARTNER_POSTS)} hint="Partners post in the Client portal" />
          <FormSelect name="revealBy" label="Who may look at a phone number or email?" options={choices(REVEAL_BY)} hint="Every look is written down with its reason" />
          <FormText name="alertEmail" label="Tell this address about interest and new posts" hint="Leave it empty for no emails" />
        </Stack>
      </Card>
      <FormSubmit sx={{ alignSelf: 'flex-start' }}>Save settings</FormSubmit>
    </Form>
  );
}
