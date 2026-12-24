/**
 * The forms' rules: the same limits and messages the Legal server checks, so a request it would refuse is caught
 * here first.
 */
import { plainTextOf, rules, y } from '@dashapp/platform-ui';
import type { SignMethod } from './api.ts';
import { toHtml } from './wording.tsx';

const SLUG = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
export const SLUG_MESSAGE = 'Use lowercase letters, numbers and single hyphens (e.g. privacy-policy)';

/** "Privacy Policy!" → "privacy-policy". */
export function slugify(input: string): string {
  return input
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
}

/** 7 to 15 digits, written with spaces, dashes, dots, brackets or a leading plus. */
export function phoneOk(value: string): boolean {
  if (!/^\+?[0-9 ()\-.]+$/.test(value)) return false;
  const digits = value.replace(/\D/g, '').length;
  return digits >= 7 && digits <= 15;
}

/** "a@x.com, b@x.com" over any number of lines. */
export const addresses = (text: string): string[] => text.split(/[\s,;]+/).filter(Boolean);

/** Text as long as it likes; the server cuts nothing off. */
const text = y.string().trim().default('');
const must = (empty: string, max: number, long: string) => text.max(max, long).required(empty);
const under = (max: number) => text.max(max, `Keep it under ${max} characters`);
const email = rules.email().required('Email is required');
const flag = y.boolean().default(false);

export const groupSchema = y.object({
  name: must('Give it a name', 80, 'Keep it under 80 characters'),
  description: under(500),
  papers: y.array().of(y.string().required()).required().min(1, 'Choose at least one paper').max(30, 'Keep at most 30 papers in a group'),
});

export const handSchema = y.object({ name: must('Name is required', 160, 'Keep it under 160 characters'), email, designation: under(160), message: under(1000) });

export const newDocumentSchema = y.object({
  title: must('Document name is required', 200, 'Document name is too long'),
  documentType: text.required('Document type is required'),
  category: text,
  description: text.max(1000, 'Description is too long'),
  content: y.string().default(''),
});

export const editDocumentSchema = newDocumentSchema.shape({ title: must('Title is required', 200, 'Document name is too long') });

export const contractSchema = y.object({
  title: must('Title is required', 200, 'Title is too long'),
  counterparty: text.max(200, 'Counterparty is too long'),
  type: text.required('Pick a type'),
  status: text.required('Pick a status'),
  value: y.number().min(0, 'Value cannot be negative').nullable().default(null),
  startDate: rules.day(),
  endDate: rules.day().test('after', 'Effective to cannot be before effective from', (end, { parent }) => !end || !parent.startDate || end >= parent.startDate),
  autoRenews: flag,
  owner: text,
  ownerEmail: rules.email(),
  description: text.max(2000, 'Description is too long'),
  content: y.string().default(''),
  documentUrl: rules.url(),
});

export type Signature = { method: SignMethod; typed: string; drawn: boolean; upload: File | null };
export const MAX_BYTES = 5 * 1024 * 1024;
export const IMAGE_TYPES = ['image/png', 'image/jpeg', 'image/webp'];

/** The way somebody signs: the one they chose, or the first that is allowed. */
export const methodOf = (signature: Signature, methods: SignMethod[]): SignMethod => (methods.includes(signature.method) ? signature.method : methods[0] ?? 'draw');

function signatureProblem(signature: Signature, method: SignMethod): string | null {
  const { typed, drawn, upload } = signature;
  if (!{ draw: drawn, type: typed.trim(), upload }[method]) return 'A signature is required';
  if (method !== 'upload' || !upload) return null;
  if (!IMAGE_TYPES.includes(upload.type)) return 'Upload a PNG, JPEG or WebP image';
  return upload.size > MAX_BYTES ? 'The signature image must be 5 MB or smaller' : null;
}

/** Who signs, and the signature in one of the ways that are allowed. */
export const signatureSchema = (methods: SignMethod[]) => y.object({
  fullName: must('Full name is required', 160, 'Full name is too long'),
  designation: must('Designation is required', 160, 'Designation is too long'),
  initials: must('Initials are required', 12, 'Initials are at most 12 characters'),
  signature: y.mixed<Signature>().defined().test('signature', (signature, { createError }) => {
    const problem = signatureProblem(signature, methodOf(signature, methods));
    return !problem || createError({ message: problem });
  }),
});

/** A consent form has a title of at most 160 characters and at least 20 characters of text. */
export const policySchema = y.object({
  title: text.required('Title is required').when('category', { is: 'consent', then: (title) => title.max(160, 'Title must be 160 characters or fewer') }),
  slug: text.matches(SLUG, SLUG_MESSAGE),
  category: text.required('Pick a category'),
  policyType: text,
  revision: text,
  status: text.required('Pick a status'),
  requiresAcceptance: flag,
  audience: text,
  classification: text,
  sortOrder: y.number().default(0),
  effectiveDate: rules.day(),
  nextReview: rules.day(),
  owner: text,
  ownerEmail: text.email('Enter a valid email address'),
  url: rules.url(),
  content: y.string().default('').when('category', {
    is: 'consent',
    then: (content) => content.test('consent', (html, { createError }) => {
      const length = plainTextOf(toHtml(html)).trim().length;
      return length >= 20 || createError({ message: length ? 'Consent text must be at least 20 characters' : 'Consent text is required' });
    }),
  }),
  smallFix: flag,
  notify: flag,
  notifySummary: under(1000),
});

export const noticeSchema = y.object({ summary: under(1000) });

export const acceptanceSchema = y.object({
  email,
  name: text,
  policyIds: y.array(y.string().defined()).min(1, 'Select at least one policy to accept').default([]),
  method: text,
  surface: text,
  signedName: text.when('method', { is: 'consent', then: (name) => name.required('Type the name the consent is signed with') }),
  organization: text,
});

const phone = text.test('phone', 'Enter a valid phone number', (value) => !value || phoneOk(value));

export const grievanceSchema = y.object({
  name: must('Name is required', 120, 'Name is too long'),
  email,
  phone: phone.when('raisedVia', { is: 'email', otherwise: (number) => number.required('Phone is required') }),
  address: text.max(500, 'Address is too long'),
  supportTicketRef: text.max(60, 'Support ticket reference is too long'),
  subject: must('Subject is required', 200, 'Subject is too long'),
  description: must('Please describe your grievance', 5000, 'Description is too long'),
  raisedVia: text,
});

export const grievanceStatusSchema = y.object({ status: text, resolution: text.max(5000, 'At most 5000 characters') });

export const officerSchema = y.object({
  name: must('Name is required', 120, 'Name is too long'),
  email: email.max(200, 'Email is too long'),
  phone: phone.max(30, 'Phone is too long').required('Phone is required'),
  address: text.max(500, 'Address is too long'),
});

export const appealSchema = y.object({
  subject: must('Say what is being appealed', 200, 'Keep it under 200 characters'),
  account: text,
  accountType: text,
  appellantName: text,
  appellantEmail: email,
  action: text,
  points: y.number().moreThan(0, 'Enter the points taken away, more than 0').nullable().default(null),
  remark: text,
  actionDate: rules.day(),
  reason: text.required('Pick a reason for the appeal'),
  message: must('Tell us why in a few words', 1000, 'Please keep it under 1000 characters'),
});

export const decisionSchema = y.object({
  decision: y.string().oneOf(['accept', 'deny'] as const).default('accept'),
  note: text.max(1000, 'Please keep the note under 1000 characters').when('decision', { is: 'deny', then: (note) => note.required('Say why the appeal is denied') }),
});

export const reportSchema = y.object({
  contentKind: text,
  contentUrl: rules.url().when('contentId', { is: (id: string) => !id, then: (url) => url.required('Say which content it is about') }),
  contentId: under(200),
  contentText: text,
  contentImage: rules.url(),
  ownerId: text,
  ownerName: text,
  ownerEmail: rules.email(),
  reporterName: text,
  reporterEmail: rules.email(),
  reason: text.required('Pick a reason'),
  details: under(2000),
});

/** A note alone needs words; a report that is taken into review or put back does not. */
export const reportNoteSchema = y.object({ note: under(5000).when('move', { is: false, then: (note) => note.required('Write a note') }), move: flag });

export const verdictSchema = y.object({
  verdict: text.required('Choose to take it down or to keep it'),
  note: under(5000),
  message: under(1000),
  tellReporters: flag,
  tellOwner: flag,
});

export const mailSchema = y.object({ subject: under(200).required('Write a subject'), message: under(5000).required('Write a message') });

export const keySchema = y.object({
  name: under(80).required('Give the key a name'),
  opens: y.array(y.string().defined()).min(1, 'Pick what it opens').default([]),
});

export const requestSchema = y.object({
  subject: under(200).required('Say what you need in a line'),
  kind: text.required('Choose what you need'),
  name: under(120).required('Enter your name'),
  email,
  department: text,
  priority: text,
  neededBy: rules.day(),
  description: under(5000).required('Tell us more about it'),
});

export const answerSchema = y.object({
  status: text,
  priority: text,
  assignee: text,
  answer: text.when('status', { is: 'declined', then: (answer) => answer.required('Say why the request is declined') }),
  contract: text,
  document: text,
});

export const templateSchema = y.object({
  title: must('Enter a name of at most 200 characters', 200, 'Enter a name of at most 200 characters'),
  makes: text,
  documentType: text.when('makes', { is: 'document', then: (type) => type.required('Document type is required') }),
  category: text,
  contractType: text,
  description: text,
  content: y.string().default('').test('wording', 'Write the wording', (html) => Boolean(plainTextOf(toHtml(html)).trim())),
  active: flag,
});

/** A value for every name a template asks for. */
export const fillSchema = (names: string[]) => y.object({
  title: text,
  counterparty: text,
  values: y.object(Object.fromEntries(names.map((name) => [name, text.required(`Fill in ${name}`)]))),
});

const person = y.object({ name: text, email, designation: text.max(160, 'Keep names and roles under 160 characters') });

/** Who is asked: signers by name, or (to accept a policy) addresses typed in one box. */
export const askSchema = (policy: boolean) => y.object({
  people: (policy ? y.array(y.object({ email })).transform((_, typed) => addresses(String(typed)).map((address) => ({ email: address }))) : y.array(person.shape({ name: must('Name is required', 160, 'Keep names and roles under 160 characters') })))
    .default([])
    .when('everyone', { is: false, then: (people) => people.min(1, 'Add at least one person') })
    .test('once', (people, { createError }) => {
      const again = people.findIndex((p, i) => people.findIndex((other) => other.email.toLowerCase() === p.email.toLowerCase()) < i);
      return again < 0 || createError({ path: `people.${again}.email`, message: 'This person is listed twice' });
    }),
  everyone: flag,
  message: text.max(1000, 'Keep the message under 1000 characters'),
  expiresInDays: rules.whole(1, 365, 'Enter 1 to 365 days').notRequired(),
  readOnly: flag,
});

/** Addresses typed in one box. */
const emails = (max: number, many: string) => y.array(y.string().defined()).transform((_, typed) => addresses(String(typed))).default([]).max(max, many)
  .test('emails', (list, { createError }) => {
    const wrong = list.find((address) => !rules.email().isValidSync(address));
    return !wrong || createError({ message: `${wrong} is not an email address` });
  });

/** One word, phrase or site on each line. */
const lines = (max: number, many: string) => y.array(y.string().defined()).transform((_, typed) => String(typed).split(/\r?\n/).map((l) => l.trim()).filter(Boolean)).default([]).max(max, many);

export const shareSchema = y.object({ to: emails(10, 'Enter 1 to 10 email addresses').min(1, 'Enter 1 to 10 email addresses'), message: text.max(1000, 'Keep the message under 1000 characters') });

const days = (least: number) => rules.whole(least, 365, `Enter ${least} to 365 days`);
export const settingsSchema = y.object({
  allowDraw: flag.test('one', 'Allow at least one way of signing', (draw, { parent }) => Boolean(draw || parent.allowType || parent.allowUpload)),
  allowType: flag,
  allowUpload: flag,
  expiryDays: days(1),
  reminderDays: days(0),
  renewalDays: days(1),
  alertEmails: emails(20, 'List at most 20 addresses'),
  receipts: flag,
  publicPages: flag,
  publicGrievances: flag,
  publicAppeals: flag,
  publicRequests: flag,
  publicReports: flag,
  detailsReasons: y.array(y.string().defined()).max(100, 'Choose at most 100').default([]),
  blockedWords: lines(200, 'List at most 200'),
  allowedDomains: lines(100, 'List at most 100'),
  checkWithAi: flag,
});

/** A text to try the check of listings on. */
export const contentCheckSchema = y.object({ subject: under(200), text: must('Enter the text to check', 20000, 'Use at most 20,000 characters') });

const agree = (say: string) => flag.oneOf([true], say);
/** The answers to an emailed link: accepting a policy, signing, or saying no. */
export const acceptSchema = y.object({ fullName: text.required('Type your full name'), agree: agree('Tick the box to accept') });
export const signSchema = (methods: SignMethod[]) => signatureSchema(methods).shape({ agree: agree('Tick the box to sign') });
export const declineSchema = y.object({ reason: must('Say why, in at most 1000 characters', 1000, 'Say why, in at most 1000 characters') });

/** Policy types offered when a policy is made (any other may be typed). */
export const POLICY_TYPES = [
  'Privacy policy', 'Terms of use', 'Cookie policy', 'Refund and cancellation', 'Shipping and delivery', 'Acceptable use', 'Community guidelines',
  'Data retention', 'Security', 'Code of conduct', 'Anti-harassment', 'Whistleblower', 'Conflict of interest', 'Vendor code',
];

/** Document types, grouped, offered when a document is made (any other type may be typed). */
export const DOCUMENT_TYPE_GROUPS: ReadonlyArray<{ group: string; category: string; options: string[] }> = [
  {
    group: 'Business & Company Documents',
    category: 'business',
    options: [
      'Memorandum of Understanding (MOU)', 'Memorandum of Association (MOA)', 'Articles of Association (AOA)', 'Partnership Deed',
      'Founders Agreement', 'Shareholders Agreement (SHA)', 'LLP Agreement', 'Joint Venture Agreement (JVA)', 'Service Level Agreement (SLA)',
      'Master Service Agreement (MSA)', 'Vendor Agreement', 'Franchise Agreement', 'Distribution Agreement', 'Agency Agreement',
    ],
  },
  {
    group: 'Website / App Legal Documents',
    category: 'website',
    options: [
      'Terms of Use', 'Terms & Conditions', 'Terms of Service (TOS)', 'Privacy Policy', 'Cookie Policy', 'Refund & Cancellation Policy',
      'Shipping & Delivery Policy', 'Community Guidelines', 'Acceptable Use Policy (AUP)', 'Content Policy', 'User Agreement',
      'End User License Agreement (EULA)', 'Copyright Policy', 'DMCA Policy', 'Disclaimer', 'Consent Policy',
    ],
  },
  {
    group: 'Employment & HR Documents',
    category: 'employment',
    options: [
      'Employment Agreement', 'Offer Letter', 'Appointment Letter', 'Internship Agreement', 'Freelancer Agreement', 'Consultant Agreement',
      'Non-Disclosure Agreement (NDA)', 'Non-Compete Agreement', 'Employee Handbook', 'HR Policy', 'POSH Policy', 'Code of Conduct',
    ],
  },
  {
    group: 'Finance & Investment Documents',
    category: 'finance',
    options: ['Investment Agreement', 'SAFE Agreement', 'Convertible Note Agreement', 'Loan Agreement', 'Escrow Agreement', 'Revenue Sharing Agreement', 'Subscription Agreement'],
  },
  {
    group: 'Intellectual Property (IP) Documents',
    category: 'ip',
    options: ['Trademark Assignment', 'Copyright Agreement', 'IP Assignment Agreement', 'Licensing Agreement', 'Patent Agreement'],
  },
  {
    group: 'Community / Event Documents',
    category: 'community',
    options: ['Community Rules', 'Partner Agreement', 'Creator Agreement', 'Influencer Agreement', 'Affiliate Agreement', 'Sponsorship Agreement', 'Event Participation Waiver', 'Volunteer Agreement'],
  },
  {
    group: 'Compliance & Governance',
    category: 'compliance',
    options: ['Board Resolution', 'Compliance Policy', 'Risk Management Policy', 'Data Processing Agreement (DPA)', 'GDPR Compliance Document', 'Information Security Policy'],
  },
  {
    group: 'Minutes & Internal Docs',
    category: 'internal',
    options: ['MOM (Minutes of Meeting)', 'Meeting Resolution', 'Internal Circular', 'SOP (Standard Operating Procedure)'],
  },
];

export const DOCUMENT_TYPES = DOCUMENT_TYPE_GROUPS.flatMap((g) => g.options.map((label) => ({ group: g.group, category: g.category, label })));

/** The category a known document type files under; unknown types keep what was chosen. */
export const categoryOfType = (type: string): string | undefined => DOCUMENT_TYPES.find((t) => t.label === type)?.category;
