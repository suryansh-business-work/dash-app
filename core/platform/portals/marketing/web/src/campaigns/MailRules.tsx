/** The organization's own kinds of email, which people can leave one by one, and the legal lines under every email. */
import {
  canManage, Card, Form, FormRows, FormSubmit, FormText, notifySuccess, orgApi, request, useApi, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Loading, Problem } from '../common.tsx';
import { mailRulesSchema } from '../schemas.ts';

export type MailKind = { key: string; label: string };
export type MailRulesValue = { kinds: MailKind[]; legal: { company: string; address: string; contact: string; privacy: string; website: string } };
export const mailRulesPath = (org: string) => `${orgApi(org)}/mail-rules`;

const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } };

export function MailRules() {
  const { org } = usePortal();
  const rules = useApi<MailRulesValue>(mailRulesPath(org.slug));
  if (!rules.data) return rules.error ? <Problem error={rules.error} retry={rules.reload} /> : <Loading />;
  return <RulesForm rules={rules.data} />;
}

function RulesForm({ rules }: Readonly<{ rules: MailRulesValue }>) {
  const { org, session } = usePortal();
  const locked = { disabled: !canManage(session, org) };
  const form = useSchemaForm(mailRulesSchema, {
    defaultValues: rules,
    onSubmit: async (v) => {
      form.reset(await request<MailRulesValue>(mailRulesPath(org.slug), { method: 'PUT', body: v }));
      notifySuccess('Kinds and footer saved.');
    },
  });
  return (
    <Form form={form} label="Kinds of email and footer">
      <Card title="Kinds of email">
        <Typography variant="body2" sx={{ mb: 2 }}>Name what you send, like Newsletter or Events, and pick one in each campaign. People can then leave only that kind and still get the others.</Typography>
        <FormRows name="kinds" label="Kind" max={12} addLabel="Add a kind" newRow={() => ({ key: '', label: '' })} {...locked}>
          {(at) => <FormText name={at('label')} label="Name" {...locked} />}
        </FormRows>
      </Card>
      <Card title="Legal footer">
        <Stack spacing={2}>
          <Typography variant="body2">These lines stand under every campaign email. Nobody who writes an email can take them out.</Typography>
          <Box sx={two}>
            <FormText name="legal.company" label="Company" hint="As it is registered." {...locked} />
            <FormText name="legal.contact" label="Contact" hint="An email address or a phone number." {...locked} />
            <FormText name="legal.address" label="Postal address" multiline minRows={2} {...locked} />
            <div />
            <FormText name="legal.privacy" label="Privacy notice" hint="Its https:// address." {...locked} />
            <FormText name="legal.website" label="Website" hint="Its https:// address." {...locked} />
          </Box>
        </Stack>
      </Card>
      {!locked.disabled && <div><FormSubmit>Save kinds and footer</FormSubmit></div>}
    </Form>
  );
}
