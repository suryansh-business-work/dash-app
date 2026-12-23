import { FormDialog, FormText, useSchemaForm, y } from '@dashapp/platform-ui';

const WHY = 'Say in a few words why you watch it (3 to 500 characters)';
const schema = y.object({ reason: y.string().trim().required(WHY).min(3, WHY).max(500, WHY) });

/** Asks why before something private opens: the reason goes to the audit trail with the opening. */
export function ReasonDialog({ title, onReason, onClose }: Readonly<{ title: string; onReason: (reason: string) => Promise<void>; onClose: () => void }>) {
  const form = useSchemaForm(schema, { defaultValues: { reason: '' }, onSubmit: async ({ reason }) => onReason(reason) });
  return (
    <FormDialog title={title} submitLabel="Watch" maxWidth="xs" form={form} onClose={onClose}>
      <FormText name="reason" label="Why do you watch it?" hint="Kept in the audit trail with your name." required multiline minRows={2} />
    </FormDialog>
  );
}
