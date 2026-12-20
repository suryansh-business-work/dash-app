/** The rules of the contest and points forms: the same limits and messages the server checks. */
import { rules, y } from '@dashapp/platform-ui';

/** The options of a quiz or poll, one per line. */
export const linesOf = (text: string) => text.split('\n').map((l) => l.trim()).filter(Boolean);
export const asksByLine = (kind: string) => kind === 'quiz' || kind === 'poll';
const picture = () => rules.url().matches(/^https:/, { message: 'Use an address that starts with https://', excludeEmptyString: true });
const option = y.object({ id: y.string().default(''), text: rules.text(200), image: y.string().default('') });

const questionOf = (kind: string) => y.object({
  id: y.string().default(''), text: rules.text(300).required('Write the question'), explain: rules.text(500),
  lines: !asksByLine(kind) ? y.string().default('') : y.string().default('')
    .test('many', 'Write 2 to 50 options, one per line', (v) => linesOf(v).length >= 2 && linesOf(v).length <= 50)
    .test('long', 'Keep each option under 200 characters', (v) => linesOf(v).every((l) => l.length <= 200)),
  options: asksByLine(kind) ? y.array().of(option).default([]) : y.array().default([]).min(kind === 'rating' ? 1 : 2, 'Add the things people pick from')
    .of(option.shape({ text: rules.text(200).required('Name it'), image: picture() })),
  correct: kind === 'quiz' ? y.number().required().test('there', 'Pick the right answer', (n, { parent }) => n < linesOf(parent.lines as string).length) : y.number().default(0),
  points: kind === 'quiz' ? rules.whole(1, 1000) : y.number().default(0),
});
const MOST: Record<string, number> = { quiz: 50, poll: 20 };

export const contestSchema = y.object({
  template: y.string().nullable().default(null).test('named', 'Give the template a name', (v) => v === null || v.trim() !== '').max(120),
  name: rules.text(120).required('Give it a name'), about: rules.text(2000), rules: rules.text(10_000), kind: y.string().required(), startsAt: y.string().default(''),
  endsAt: y.string().default('').test('after', 'It has to end after it starts', (v, { parent }) => !v || !parent.startsAt || v > parent.startsAt),
  questions: y.array().default([]).when('kind', ([kind], plain) => (kind === 'draw' ? plain : plain.of(questionOf(String(kind))).min(1, 'Add a question').max(MOST[String(kind)] ?? 1))),
  scale: rules.whole(2, 10), winner: y.string().required(), winners: rules.whole(1, 100), tie: y.string().required(), drawFrom: rules.whole(0, 100),
  rewards: y.array().default([]).max(20).of(y.object({
    from: rules.whole(1, 100), title: rules.text(120).required('Name the reward'), about: rules.text(500),
    to: rules.whole(1, 100).test('after', 'The last place comes after the first', (to, { parent }) => !(to < parent.from))
      .test('wins', 'Fewer places win than that', (to, ctx) => !(to > Number((ctx as unknown as { from: Array<{ value: { winners: unknown } }> }).from[1]!.value.winners))),
  })),
  results: y.string().required(), reveal: y.string().required(), consent: rules.text(400).required('Say what people agree to'), news: rules.text(400),
  checkEmail: y.boolean().default(true), listed: y.boolean().default(true), tellWinners: y.boolean().default(true), maxEntries: rules.whole(0, 50_000), thanks: rules.text(500),
});
export const templateNameSchema = y.object({ name: rules.text(120).required('Give the template a name') });
export const outSchema = y.object({ why: rules.text(300).required('Say why') });
/** Publishing; a correction needs its reason. */
export const publishSchema = y.object({
  correction: y.boolean().default(false), reviewer: rules.email(),
  reason: rules.text(500).when('correction', ([c], plain) => (c ? plain.required('Say what was wrong').min(3, 'Say what was wrong') : plain)),
});

// ---- Points ----
export const planSchema = y.object({
  boards: y.array().default([]).min(1, 'Keep at least one board').max(10).of(y.object({
    id: rules.text(40).required('Give it a short name for its address').matches(/^[a-z0-9-]+$/, 'Use small letters, digits and hyphens')
      .test('once', 'Another board has this address', (id, ctx) => (ctx as unknown as { from: Array<{ value: { boards: Array<{ id: string }> } }> }).from[1]!.value.boards.filter((b) => b.id === id).length < 2),
    name: rules.text(60).required('Give the board a name'), about: rules.text(500), public: y.boolean().default(false), top: rules.whole(3, 100),
  })),
  rules: y.array().default([]).max(40).of(y.object({
    name: rules.text(60).required('Say what people read in their history'), source: y.string().required(), points: rules.whole(0, 100_000),
    board: y.string().default('').test('picked', 'Pick a board', (v) => Boolean(v)).test('once', 'This action counts on this board already', (board, ctx) => {
      const rows = (ctx as unknown as { from: Array<{ value: { rules: Array<{ board: string; source: string }> } }> }).from[1]!.value.rules;
      return rows.filter((r) => r.board === board && r.source === ctx.parent.source).length < 2;
    }),
    per: rules.money().max(1e9).default(0), most: rules.whole(0, 1_000_000), perDay: rules.whole(0, 1000), on: y.boolean().default(false),
  })),
  rewards: y.array().default([]).max(50).of(y.object({
    board: y.string().required('Pick a board'), period: y.string().required(), from: rules.whole(1, 100), title: rules.text(120).required('Name the reward'), about: rules.text(500),
    to: rules.whole(1, 100).test('after', 'The last place comes after the first', (to, { parent }) => !(to < parent.from)), on: y.boolean().default(true),
  })),
  lowest: rules.whole(-100_000, 0),
});
export const giveSchema = y.object({
  board: y.string().required('Pick a board'), email: rules.email().required('Give their email address'), name: rules.text(120),
  points: rules.whole(-100_000, 100_000).test('some', 'Give a number, but not 0', (n) => n !== 0), note: rules.text(300).required('Say why, for the history').min(3, 'Say why, for the history'),
});

// ---- The public page ----
export const enterSchema = y.object({
  name: rules.text(120).required('Give your name'), email: rules.email().required('Give your email address'),
  shown: rules.text(40).test('plain', 'Pick a name without an address or number', (v) => !v.includes('@') && v.replace(/\D/g, '').length <= 6),
  consent: y.boolean().default(false).oneOf([true], 'Tick the box to take part'), news: y.boolean().default(false), website: y.string().default(''),
});
export const codeSchema = y.object({ code: rules.text(10).required('Type the code from the email').matches(/^\d{6}$/, 'The code has 6 digits') });
