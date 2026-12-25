/** What a message may be, as the form of the composer checks it. */
import { y } from '@dashapp/platform-ui';
import type { ChatFile } from './api.ts';

/** The most characters of a message. */
export const MOST = 4000;
/** The most files of a message, and the largest one. */
export const MOST_FILES = 10;
export const MOST_MB = 25;

/** A file picked for a message; `file` is there once the server has it. */
export type Added = { id: number; name: string; key?: string; file?: ChatFile };

export const messageSchema = y.object({
  files: y.array(y.mixed<Added>().required()).default([]).test('arrived', 'Wait until every file has arrived', (v) => v.every((f) => f.key)),
  text: y.string().trim().default('').max(MOST, `Keep it to ${MOST} characters`)
    .test('something', 'Write a message', (v, { parent }) => Boolean(v) || (parent as { files: Added[] }).files.length > 0),
});
