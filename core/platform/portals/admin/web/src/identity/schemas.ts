/** The rules of the forms for identity documents: the limits and messages the server checks. */
import { rules, y } from '@dashapp/platform-ui';
import type { Kind } from './api.ts';

const text = (max: number) => y.string().trim().default('').max(max, `Use at most ${max} characters.`);

const kind = y.object({
  key: y.string().default(''),
  label: text(80).required('Use from 1 to 80 characters.'),
  on: y.boolean().defined(),
  hint: text(300),
  number: y.string().oneOf(['none', 'last', 'full']).defined(),
  format: text(40),
  file: y.boolean().defined().when(['on', 'number'], ([on, number], schema) => (on && number === 'none' ? schema.oneOf([true], 'Ask for a number, a file or both.') : schema)),
  expires: y.boolean().defined(),
});
export const settingsSchema = y.object({
  intro: text(2000),
  perDay: rules.whole(1, 50, 'Enter a whole number from 1 to 50.'),
  kinds: y.array(kind).defined().max(30, 'Use at most 30.'),
});

export const askSchema = y.object({
  people: y.array(y.string().defined()).defined().min(1, 'Choose from 1 to 50 people.').max(50, 'Choose from 1 to 50 people.'),
  kinds: y.array(y.string().defined()).defined().min(1, 'Choose at least one document.'),
  note: text(1000),
  dueOn: rules.day(),
});

export const decideSchema = y.object({
  action: y.string().required('Choose what to do.'),
  text: text(1000).when('action', ([action], schema) => (action && action !== 'approve' ? schema.required('Say why, the person reads it.') : schema)),
});

/** Letters, digits, or either, as the organization wrote the number's shape. */
const SHAPE: Record<string, RegExp> = { A: /[A-Z]/, 9: /\d/, '*': /[A-Z\d]/ };
const plain = (value: string) => value.toUpperCase().replace(/[\s./-]/g, '');
export function fits(number: string, format: string): boolean {
  const [given, like] = [plain(number), [...plain(format)]];
  if (like.length === 0) return /^[A-Z\d]{3,40}$/.test(given);
  return given.length === like.length && like.every((f, i) => (SHAPE[f] ? SHAPE[f].test(given[i]!) : f === given[i]));
}

export const sendSchema = (kind: Kind) => y.object({
  person: y.string().default(''),
  number: text(80).test('shape', kind.format ? `Enter the number like ${kind.format} (A is a letter, 9 a digit).` : 'Enter the number as it is printed: 3 to 40 letters and digits.',
    (value) => kind.number === 'none' || fits(value, kind.format)),
  nameOn: text(120).required('Enter the name as it is on the document.'),
  expiresOn: kind.expires ? rules.day().required('Enter the day it ends.') : y.string().default(''),
  files: y.array(y.object({ id: y.number().defined(), name: y.string().defined(), key: y.string() })).defined()
    .min(kind.file ? 1 : 0, 'Add from 1 to 5 pictures or PDF files.')
    .test('arrived', 'Wait until every file is sent.', (files) => files.every((f) => f.key)),
});
