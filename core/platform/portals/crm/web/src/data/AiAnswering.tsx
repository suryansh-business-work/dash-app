/**
 * CRM › Incoming calls: when the AI agent takes calls to the organization's number (never, when nobody does, always)
 * and what it says. Owners and admins choose; the calls it took land on the caller's lead with their words.
 */
import {
  Card, Form, FormRadio, FormSelect, FormSubmit, FormSwitch, FormText, Loading, notifySuccess, Problem, request, SectionHeader, useApi, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { crmPath } from '../api.ts';
import { listCallPrompts } from './api.ts';
import { useEffect, useState } from 'react';

type When = 'never' | 'unanswered' | 'always';
export type Answering = { when: When; prompt: string; instructions: string; firstMessage: string; newLeads: boolean; number: string; revision: number; canManage: boolean };

export const answeringPath = (org: string) => `${crmPath(org)}/settings/ai-answering`;

const WHEN: Array<{ value: When; label: string }> = [
  { value: 'never', label: 'Never' },
  { value: 'unanswered', label: 'When nobody takes the call' },
  { value: 'always', label: 'Always, and no phone of ours rings' },
];
const START = { when: 'never' as When, prompt: '', instructions: '', firstMessage: '', newLeads: true };

export const answeringSchema = y.object({
  when: y.string<When>().defined(),
  prompt: y.string().default(''),
  instructions: y.string().trim().max(4000, 'Keep it to 4000 characters').default('').when(['when', 'prompt'], ([when, prompt], s) => (
    when !== 'never' && !prompt ? s.required('Write what the agent should do, or pick a call prompt') : s)),
  firstMessage: y.string().trim().max(300, 'Keep it to 300 characters').default(''),
  newLeads: y.boolean().defined(),
});

export function AiAnswering({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const answer = useApi<Answering>(answeringPath(org.slug));
  const [prompts, setPrompts] = useState<Array<{ value: string; label: string }>>([]);
  useEffect(() => {
    // Without the list the agent can still be told what to do in words.
    listCallPrompts(org.slug, { search: '', page: 1, pageSize: 100, sort: null, filters: [] })
      .then((p) => setPrompts(p.rows.filter((one) => one.active).map((one) => ({ value: one.id, label: one.name })))).catch(() => setPrompts([]));
  }, [org.slug]);
  const { number, revision, canManage, ...saved } = answer.data ?? { ...START, number: '', revision: 0, canManage: false };
  const form = useSchemaForm(answeringSchema, {
    defaultValues: START,
    values: saved,
    onSubmit: async (values) => {
      const now = await request<Answering>(answeringPath(org.slug), { method: 'PUT', body: { ...values, revision } });
      notifySuccess(now.when === 'never' ? 'Saved. The AI agent takes no calls.' : `Saved. The AI agent answers at ${now.number}.`);
      answer.reload();
    },
  });
  const on = form.watch('when') !== 'never';

  if (answer.error && !answer.data) return <Problem error={answer.error} retry={answer.reload} />;
  if (!answer.data) return <Loading label="Loading how calls are answered" />;

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Let an AI agent take the calls nobody picks up, or all of them. What was said lands on the caller’s lead, with a summary." />
      <Card title="AI agent on incoming calls">
        <Form form={form}>
          <Typography variant="body2" color="text.secondary">
            The agent of your AI voice agent connection takes calls to a calling connection with “Ring people” switched on in Integrations. The provider charges each call, and callers are told that they talk with an AI.
          </Typography>
          {number && <Typography variant="body2">The agent also answers at {number}.</Typography>}
          <FormRadio name="when" label="The AI agent answers" options={WHEN} disabled={!canManage} />
          {on && (
            <>
              <FormText name="instructions" label="What it should do and know" multiline minRows={4} disabled={!canManage} hint="Such as opening hours, what you offer, and what to ask the caller." />
              <FormSelect name="prompt" label="Call prompt" none="None" options={prompts} disabled={!canManage} />
              <FormText name="firstMessage" label="First sentence" disabled={!canManage} hint="What a caller hears first. Empty: the agent greets them in its own words." />
              <FormSwitch name="newLeads" label="Make a lead of callers the CRM does not know" disabled={!canManage} />
            </>
          )}
          {canManage && <FormSubmit>Save</FormSubmit>}
        </Form>
      </Card>
    </Stack>
  );
}
