/** The rules of the review and of the settings: the limits and messages the server checks. */
import { rules, y } from '@dashapp/platform-ui';

const text = (max: number) => y.string().trim().default('').max(max, `Use at most ${max} characters.`);
const needed = (max: number) => text(max).required(`Use from 1 to ${max} characters.`);
const key = () => y.string().default('');

const WHY: Record<string, string> = { ask: 'Write your question.', reply: 'Write your answer.', decline: 'Say why, the person reads it.' };
export const answerSchema = y.object({
  action: y.string().required('Choose what to do.'),
  text: text(4000).when('action', ([action], schema) => (WHY[action as string] ? schema.required(WHY[action as string]!) : schema)),
  partner: y.string().default(''),
});
export const noteSchema = y.object({ text: text(4000) });

export const TYPES = { text: 'Short text', longtext: 'Long text', number: 'Number', date: 'Date', url: 'Web address', select: 'One of a list' } as const;
const FEW = 'Give from 2 to 30 answers of at most 100 characters.';
const question = y.object({
  key: key(),
  label: needed(200),
  type: y.string().oneOf(Object.keys(TYPES)).required(),
  required: y.boolean().defined(),
  options: y.array(y.string().defined()).default([]).when('type', ([type], schema) => (type === 'select'
    ? schema.min(2, FEW).max(30, FEW).test('short', FEW, (all) => all!.every((o) => o.length <= 100))
    : schema.transform(() => []))),
  help: text(300),
});
const items = () => y.array(y.object({ key: key(), label: needed(200), required: y.boolean().defined() })).defined().max(20);

export const settingsSchema = y.object({
  open: y.boolean().defined(),
  area: y.boolean().defined(),
  word: needed(40),
  words: needed(40),
  title: needed(120),
  intro: text(2000),
  consent: text(1000).when('open', ([open], schema) => (open ? schema.required('Say what applicants agree to before you open applications.') : schema)),
  questions: y.array(question).defined().max(20),
  filesHint: text(300),
  papers: items(),
  checklist: items(),
  reapplyDays: rules.whole(0, 365, 'Enter a whole number from 0 to 365.'),
  answerDays: rules.whole(1, 60, 'Enter a whole number from 1 to 60.'),
  meetings: text(100),
});
