/** The rules of the pages for people outside the organization: the limits and messages the server checks. */
import { msg, y } from '@dashapp/platform-ui';
import type { Question, SentFile } from './api.ts';

const text = (max: number) => y.string().trim().default('').max(max, `At most ${max} characters`);
const files = () => y.array(y.mixed<SentFile>().defined()).default([]);
/** An empty field passes: whether one is needed is said apart. */
const filled = (passes: (v: string) => boolean) => (v: string | undefined) => !v || passes(v);

const ADDRESS = msg('Enter an email address like name@example.com');
export const emailSchema = y.object({
  email: text(254).required(ADDRESS).test('email', ADDRESS, filled((v) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(v))),
  website: y.string().default(''),
});
export const codeSchema = y.object({
  code: y.string().transform((typed: string) => typed.replace(/\D/g, '')).default('').matches(/^\d{6}$/, msg('Type the 6 digits from the email.')),
});

const CHECKS: Record<string, [(v: string) => boolean, string]> = {
  number: [(v) => Number.isFinite(Number(v)), msg('Enter a number.')],
  url: [(v) => /^https?:\/\//.test(v), msg('Enter an address that starts with https://.')],
};

function answer(q: Question) {
  let one = text(q.type === 'longtext' ? 4000 : 300);
  const check = CHECKS[q.type];
  if (check) one = one.test('kind', check[1], filled(check[0]));
  return q.required ? one.required(msg('Answer this question.')) : one;
}

/** The application form of one organization: its own questions, and a kind when it offers any. */
export const applicationSchema = (questions: Question[], kinds: boolean) => y.object({
  kind: kinds ? y.string().required(msg('Choose what you apply for.')) : y.string().default(''),
  name: text(120).required(msg('Enter your name.')),
  company: text(160),
  phone: text(30),
  answers: y.object(Object.fromEntries(questions.map((q) => [q.key, answer(q)]))),
  files: files(),
  consent: y.boolean().oneOf([true], msg('Tick this to go on.')).required(),
});

export const replySchema = y.object({ text: text(4000).required(msg('Write a message.')), files: files() });
export const supportSchema = y.object({ title: text(160).required(msg('Say what it is about.')), text: text(4000).required(msg('Write a message.')), files: files() });
export const serviceSchema = y.object({ about: y.string().required(msg('Choose one from the list.')), text: text(4000), files: files() });
export const paperSchema = y.object({ text: text(4000), files: files().min(1, msg('Add the document.')) });
export const periodSchema = y.object({
  from: y.string().required(msg('Choose the first day.')),
  to: y.string().required(msg('Choose the last day.')).test('order', msg('This day is before the first one.'), (to, { parent }) => !to || to >= parent.from),
});
