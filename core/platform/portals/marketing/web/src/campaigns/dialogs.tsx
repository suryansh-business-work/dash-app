/** The campaign dialogs: a test, asking for approval, and keeping a group of people as an audience. */
import { FormDialog, FormStaff, FormText, notifySuccess, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import { plural } from '../common.tsx';
import { keepSchema, submitSchema, testSchema } from '../schemas.ts';
import { keepAudience, sendTest } from './api.ts';

export function TestDialog({ id, email, onClose }: Readonly<{ id: string; email: boolean; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(testSchema, {
    defaultValues: { to: '' },
    onSubmit: async ({ to }) => {
      const { sent } = await sendTest(org.slug, id, to.split(/[,;\n]+/).map((x) => x.trim()).filter(Boolean), '');
      notifySuccess(`Test sent to ${sent.join(', ')}.`);
      onClose();
    },
  });
  return (
    <FormDialog
      title="Send a test"
      description={email ? 'Leave it empty to use the test addresses of the sending rules. Tests are not counted.' : 'Phone numbers with their country code. Tests are not counted.'}
      submitLabel="Send test"
      busyLabel="Sending…"
      onClose={onClose}
      form={form}
    >
      <FormText name="to" label={email ? 'Email addresses' : 'Phone numbers'} hint="One a line, at most 10." multiline minRows={2} />
    </FormDialog>
  );
}

/** Sends a piece of work to the approval queue; `approving` says what a yes does. */
export function SubmitDialog({ what, approving, send, onClose, onDone }: Readonly<{
  what: string; approving: string; send: (reviewer: string, note: string) => Promise<unknown>; onClose: () => void; onDone: () => void;
}>) {
  const form = useSchemaForm(submitSchema, {
    defaultValues: { reviewer: '', note: '' },
    onSubmit: async ({ reviewer, note }) => {
      await send(reviewer, note);
      notifySuccess('Waiting for approval.');
      onDone();
    },
  });
  return (
    <FormDialog title="Ask for approval" description={`${what} cannot change while it waits. ${approving}`} submitLabel="Ask" busyLabel="Asking…" onClose={onClose} form={form}>
      <FormStaff name="reviewer" label="Reviewer (optional)" hint="Empty: any manager." />
      <FormText name="note" label="Note (optional)" multiline minRows={2} />
    </FormDialog>
  );
}

export function KeepDialog({ campaign, which, suggestion, onClose }: Readonly<{ campaign: string; which: string; suggestion: string; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(keepSchema, {
    defaultValues: { name: suggestion.slice(0, 120) },
    onSubmit: async ({ name }) => {
      const { people } = await keepAudience(org.slug, campaign, name, which);
      notifySuccess(`Audience made with ${plural(people, 'person', 'people')}.`);
      onClose();
    },
  });
  return (
    <FormDialog title="Keep these people as an audience" description="A fixed list for a follow-up: for example everyone who did not open." submitLabel="Make the audience" onClose={onClose} form={form}>
      <FormText name="name" label="Name" />
    </FormDialog>
  );
}
