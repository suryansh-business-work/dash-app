/** The rules of the forms about goals, reviews, trainings, attendance, requests and a manager's answers: the server's, checked here first. */
import { rules, y, type FileValue } from '@dashapp/platform-ui';

const NOTE_MAX = 2000;
const REVIEW_MAX = 8000;
const assessment = () => rules.text(REVIEW_MAX).required('Write your assessment.').min(10, 'Write at least 10 characters.');
/** Up to one decimal, from 0 to `max`; empty passes. */
const share = (max: number) => y.number().typeError('Enter a number.').min(0).max(max);

export const goalSchema = y.object({
  done: y.boolean().required(),
  progress: share(100).when('done', ([done], s) => (done ? s : s.required('Say how far you are.'))),
  note: rules.text(NOTE_MAX),
});

export const selfSchema = y.object({ assessment: assessment() });

export const trainingSchema = y.object({
  status: y.string().oneOf(['in-progress', 'completed']).required('Say if you started or finished it.'),
  certificate: rules.url(),
  note: rules.text(NOTE_MAX),
});

export const attendanceSchema = y.object({ status: y.string().required('Choose how you work today.'), note: rules.text(500) });

export const requestSchema = y.object({
  title: rules.text(200).required('Say what you need.'),
  type: y.string().required('Choose a type.'),
  priority: y.string().oneOf(['low', 'medium', 'high']).required(),
  neededBy: rules.day(),
  details: rules.text(5000),
});

export const answerSchema = y.object({
  decision: y.string().oneOf(['approved', 'declined'] as const).required(),
  note: rules.text(500).when('decision', ([decision], s) => (decision === 'declined' ? s.required('Say why you decline it').min(3, 'Say why you decline it') : s)),
});

export const goalNoteSchema = y.object({ note: rules.text(NOTE_MAX).required('Write a note.') });

export const managerSchema = y.object({
  rating: y.string().required('Choose a rating.'),
  score: share(10).nullable().default(null),
  assessment: assessment(),
  actionPlan: rules.text(REVIEW_MAX),
});

const files = () => y.array().of(y.mixed<FileValue>().required()).default([]);
export const ticketSchema = y.object({
  subject: rules.text(200).required('Say what it is about.'),
  category: y.string().required('Choose who can help.'),
  priority: y.string().oneOf(['low', 'medium', 'high']).required(),
  description: rules.text(5000).required('Say what happened.'),
  files: files(),
});
export const replySchema = y.object({
  text: rules.text(5000).required('Write something.'),
  internal: y.boolean().required(),
  // A note has no files: they would be the asker's too.
  files: files().when('internal', ([internal], s) => (internal ? s.transform(() => []) : s)),
});
export const giveSchema = y.object({ assignee: y.string().ensure() });
export const whySchema = y.object({ reason: rules.text(5000).required('Say why it cannot wait.') });

export const acceptSchema = y.object({
  read: y.boolean().required().oneOf([true], 'Read it first, then tick this.'),
  signedName: rules.text(120).required('Type your name to sign.'),
});

export const signSchema = y.object({
  agree: y.boolean().required().oneOf([true], 'Read it first, then tick this.'),
  signedName: rules.text(160).required('Type your name to sign.'),
  designation: rules.text(160).required('Say what you are here, such as your job title.'),
  initials: rules.text(12).required('Type your initials.'),
});
export const declineSchema = y.object({ reason: rules.text(1000).required('Say why you do not sign it.') });

export const handOverSchema = (today: string) => y.object({
  toEmail: y.string().required('Choose who answers for you.'),
  startDate: rules.day().required('Choose the first day.').test('ahead', 'Choose today or a later day.', (d) => !d || d >= today),
  endDate: rules.day().required('Choose the last day.').when('startDate', ([start], s) => s.test('order', 'The last day cannot be before the first day.', (d) => !d || !start || d >= start)),
  note: rules.text(500),
});
