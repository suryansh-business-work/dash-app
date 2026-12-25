/** The transcription forms' rules: the same limits and messages the speech service checks. */
import { y } from '@dashapp/platform-ui';
import { MAX_MB } from './api.ts';

export const LINE_CHARS = 1000;
const seconds = y.number().typeError('Write the time in seconds, like 12.5').required('Write the time in seconds, like 12.5').min(0, 'Start at 0 or later');

/** A recording to write down: a sound or video file up to the size the server keeps, and the language spoken. */
export const recordingSchema = y.object({
  file: y.mixed<File>().required('Choose a recording')
    .test('kind', 'Choose a sound or video file', (f) => !f || /^(audio|video)\//.test(f.type))
    .test('size', `A recording can be at most ${MAX_MB} MB`, (f) => !f || f.size <= MAX_MB * 1024 * 1024),
  language: y.string().required('Choose a language'),
});

/** The lines of a finished transcription: words in each, in order, each ending after it starts. */
export const linesSchema = y.object({
  lines: y.array(y.object({
    start: seconds,
    end: seconds.test('after', 'End after the start', function after(end) { return end >= Number(this.parent.start); }),
    speaker: y.string().trim().max(60, 'Use at most 60 characters.').default(''),
    text: y.string().trim().required('Write what is said').max(LINE_CHARS, `At most ${LINE_CHARS} characters`),
  })).required().test('order', 'Lines follow each other', function order(lines) {
    const at = lines.findIndex((l, i) => i > 0 && Number(l.start) < Number(lines[i - 1]!.start));
    return at < 0 || this.createError({ path: `${this.path}[${at}].start`, message: 'Start after the line before starts' });
  }),
});

/** A score a manager puts in place of the AI's, with the reason. */
export const correctionSchema = y.object({
  score: y.number().typeError('Use a score from 0 to 100.').required('Use a score from 0 to 100.').integer('Use a score from 0 to 100.').min(0, 'Use a score from 0 to 100.').max(100, 'Use a score from 0 to 100.'),
  why: y.string().trim().required('Say why this score is right.').max(600, 'Use at most 600 characters.'),
});
