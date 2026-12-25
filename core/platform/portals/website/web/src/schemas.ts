/**
 * The Website portal's form rules, checked on the field before sending. They match the server's (rules.rs), so a
 * form never sends what the server would refuse; the server checks again.
 */
import { orgCurrency, rules, y } from '@dashapp/platform-ui';
import { cssProblem, htmlProblem } from './sites/code.ts';

export const JOB_LIMITS = {
  title: 160, slug: 180, department: 80, summary: 500, description: 10_000, location: 120, education: 160, email: 254,
  seoTitle: 70, seoDescription: 170, experience: 60, openings: 10_000, salary: 1_000_000_000, lines: 30, lineLength: 300,
  hrName: 120, expiryDays: 365,
} as const;
const L = JOB_LIMITS;

export const EMPLOYMENT_TYPES = [['full-time', 'Full-time'], ['part-time', 'Part-time'], ['internship', 'Internship'], ['contract', 'Contract'], ['freelance', 'Freelance'], ['temporary', 'Temporary']] as const;
export const WORK_MODES = [['on-site', 'On-site'], ['remote', 'Remote'], ['hybrid', 'Hybrid']] as const;
export const SALARY_PERIODS = [['month', 'Per month'], ['year', 'Per year']] as const;

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const PHONE = /^\+?\d{6,15}$/;
const SITE_PATH = /^\/(?:[a-z0-9]+(?:[-/][a-z0-9]+)*)?$/;
const NAV_URL = /^(\/\S*|https?:\/\/\S+|mailto:\S+|tel:\S+)$/;
export const SLUG = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

/** Non-blank lines, trimmed (a bullet list kept one item per line). */
export const linesOf = (s: string): string[] => s.split(/\r?\n/).map((x) => x.trim()).filter(Boolean);

/** `my-role` from "My Role!" (at most 180 characters). */
export function slugify(s: string): string {
  return s.toLowerCase().normalize('NFKD').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, L.slug).replace(/-+$/, '');
}

const WEB_LINK = /^https?:\/\/\S+$/;
const HR_PHONE = 'HR contact must be digits with optional + prefix';
const needed = (what: string, max: number) => rules.text(max).required(`${what} is required`);
const wholeOrNone = (max = 4_294_967_295, above = `Must be at most ${max}`) =>
  y.number().typeError('Enter a whole number').integer('Enter a whole number').min(0, 'Enter a whole number').max(max, above).nullable().default(null);
const lines = () => y.string().nullable().default(null)
  .transform((_, typed: unknown) => linesOf(String(typed)).join('\n') || null)
  .test('lines', `At most ${L.lines} lines`, (v) => !v || linesOf(v).length <= L.lines)
  .test('long', `Each line can have at most ${L.lineLength} characters`, (v) => !v || linesOf(v).every((x) => x.length <= L.lineLength));
const notBelow = (least: string) => (v: number | null, { parent }: { parent: Record<string, number | null> }) => v === null || parent[least] === null || v >= parent[least]!;

/** A job post; `imageUrl` travels beside its values. The apply-by date ends with that day (UTC). */
export const jobSchema = y.object({
  title: needed('Job title', L.title),
  slug: rules.textOrNull(L.slug).transform((v: string | null) => v && (slugify(v) || v)).matches(SLUG, 'Use letters and digits in the web address'),
  department: needed('Department', L.department), summary: needed('Summary', L.summary), description: needed('Description', L.description),
  employmentType: y.string().required('Employment type is required'), workMode: y.string().required('Work mode is required'),
  location: needed('Location', L.location),
  experienceMin: wholeOrNone(L.experience),
  experienceMax: wholeOrNone(L.experience).test('range', 'Maximum experience cannot be below the minimum', notBelow('experienceMin')),
  education: rules.textOrNull(L.education), openings: wholeOrNone(L.openings),
  salaryMin: wholeOrNone(L.salary).test('figure', 'Add a salary figure or hide the salary', (v, { parent }) => v !== null || parent.salaryMax !== null || !parent.showSalary),
  salaryMax: wholeOrNone(L.salary).test('range', 'Maximum salary cannot be below the minimum', notBelow('salaryMin')),
  salaryCurrency: rules.textOrNull().matches(/^[A-Z]{3}$/, 'Currency is a three-letter code'), salaryPeriod: rules.textOrNull(),
  showSalary: y.boolean(), responsibilities: lines(), requirements: lines(), niceToHave: lines(), skills: lines(), benefits: lines(),
  applyBy: rules.textOrNull().transform((v: string | null) => v && `${v}T23:59:59Z`), applicationsClosed: y.boolean(),
  hrEmail: rules.textOrNull(L.email).matches(EMAIL, 'Enter a valid HR email'), hrPhone: rules.textOrNull().matches(PHONE, HR_PHONE),
  seoTitle: rules.textOrNull(L.seoTitle), seoDescription: rules.textOrNull(L.seoDescription), published: y.boolean(), sortOrder: wholeOrNone(),
  imageUrl: rules.text(1000).matches(WEB_LINK, { message: 'Use an http(s) link to a picture', excludeEmptyString: true }),
});

const emptyJob = {
  title: '', slug: '', department: '', summary: '', description: '', employmentType: 'full-time', workMode: 'on-site', location: '',
  experienceMin: '', experienceMax: '', education: '', openings: '', salaryMin: '', salaryMax: '', salaryCurrency: '', salaryPeriod: 'year',
  showSalary: false, responsibilities: '', requirements: '', niceToHave: '', skills: '', benefits: '', applyBy: '', applicationsClosed: false,
  hrEmail: '', hrPhone: '', seoTitle: '', seoDescription: '', published: true, sortOrder: '', imageUrl: '',
};
type JobForm = typeof emptyJob;

/** The form for a saved job, or an empty one with the settings' HR contact left to the default. */
export function jobForm(values: Record<string, unknown> | null): JobForm {
  const kept = Object.entries(emptyJob).map(([key, empty]) => {
    const value = values?.[key];
    if (typeof empty === 'boolean') return [key, typeof value === 'boolean' ? value : empty];
    return [key, values ? String(value ?? '') : empty];
  });
  const form = Object.fromEntries(kept) as JobForm;
  return { ...form, applyBy: form.applyBy.slice(0, 10), salaryCurrency: form.salaryCurrency || orgCurrency() };
}

// ---- Careers settings ----

export const settingsSchema = y.object({
  hrEmail: rules.text(L.email).required('HR email is required').matches(EMAIL, { message: 'Enter a valid HR email', excludeEmptyString: true }),
  hrName: rules.textOrNull(L.hrName),
  hrPhone: rules.textOrNull().matches(PHONE, HR_PHONE),
  countryCode: rules.textOrNull().matches(/^[A-Z]{2}$/, 'Country code is two letters, like IN'),
  defaultExpiryDays: wholeOrNone(L.expiryDays, `At most ${L.expiryDays} days`),
  showClosedJobs: y.boolean(), showApplicantCount: y.boolean(), requirePhone: y.boolean(), requireResume: y.boolean(), notifyHr: y.boolean(),
  confirmApplicants: y.boolean(),
});

// ---- Form settings ----

/** A list typed in one box. */
const listed = (split: (typed: string) => string[]) => y.array(y.string().defined()).transform((_, typed: unknown) => split(String(typed))).default([]);

export const formsSchema = y.object({
  alertEmails: listed((s) => [...new Set(s.toLowerCase().split(/[\s,;]+/).filter(Boolean))])
    .test('emails', 'List emails like hello@example.com, separated by commas', (emails) => emails.every((e) => EMAIL.test(e)))
    .max(10, 'At most 10 emails'),
  autoReply: y.boolean(), replySubject: rules.textOrNull(150), replyText: rules.textOrNull(4000),
  welcome: y.boolean(), welcomeSubject: rules.textOrNull(150), welcomeText: rules.textOrNull(4000),
  allowFiles: y.boolean(), askQuestion: y.boolean(),
});

// ---- Navigation ----

export const navSchema = y.object({
  label: rules.text(80).required('Give the link a label'),
  url: rules.text(2000).required('Where does the link go?')
    .matches(NAV_URL, { message: 'Use a site path like /about, an http(s) link, mailto: or tel:', excludeEmptyString: true }),
  area: y.string().oneOf(['header', 'footer'], 'Choose header or footer'),
  group: rules.textOrNull(60), sortOrder: wholeOrNone(), newTab: y.boolean(), active: y.boolean(),
});

// ---- Error pages ----

export const ERROR_PAGES = [
  { code: '404', path: '/404', title: 'Page not found', hint: 'Shown when an address has no page.' },
  { code: '500', path: '/500', title: 'Something went wrong', hint: 'Shown when the site fails to build a page.' },
  { code: '503', path: '/503', title: 'Back soon', hint: 'Shown while the site is down for maintenance.' },
] as const;

// ---- Sites ----

const webLink = () => rules.textOrNull(2000).matches(WEB_LINK, 'Use an http(s) link');
const key = (missing: string) => rules.text().required(missing).matches(SLUG, { message: 'A key is lowercase letters, digits and hyphens', excludeEmptyString: true });

function isJson(text: string): boolean {
  try {
    JSON.parse(text);
    return true;
  } catch {
    return false;
  }
}
/** The words or paths of a box, one per line or separated by commas. */
const listOf = (s: string): string[] => [...new Set(s.split(/[\s,]+/).filter(Boolean))];

/** What search engines and shared links show, for a site (its defaults) and for a page. */
const shareShape = {
  seoTitle: rules.textOrNull(70), ogImageUrl: webLink(), ogTitle: rules.textOrNull(120), ogDescription: rules.textOrNull(300), keywords: rules.textOrNull(300),
  jsonLd: rules.textOrNull(10_000).test('json', 'This is not valid JSON', (v) => !v || isJson(v)),
};

export const siteSchema = y.object({
  name: rules.text(120).required('Name the site'),
  key: key('Give the site a key'),
  domains: listed((s) => listOf(s.toLowerCase()))
    .test('domains', 'List domains like example.com, separated by commas', (all) => all.every((d) => /^[a-z0-9.-]+\.[a-z]{2,}$/.test(d))),
  active: y.boolean(), faviconUrl: webLink(), seoDescription: rules.textOrNull(170), twitterCard: rules.textOrNull(),
  headerFragment: rules.textOrNull(), footerFragment: rules.textOrNull(), hideFromSearch: y.boolean(),
  blockedPaths: listed(listOf).test('paths', 'Start each path with /, like /thank-you', (all) => all.every((p) => p.startsWith('/'))),
  language: rules.textOrNull().matches(/^[a-z]{2,3}$/, { message: 'Use the short code of a language, like en or hi', excludeEmptyString: true }),
  markets: listed((s) => listOf(s.toLowerCase().replace(/_/g, '-')))
    .test('markets', 'List languages like hi, or with a country like de-at', (all) => all.every((m) => /^[a-z]{2,3}(-[a-z]{2})?$/.test(m)))
    .max(20, 'Use at most 20 languages and countries'),
  autoTranslate: y.boolean(),
  collections: y.array(y.string().defined()).defined(),
  blogPath: rules.textOrNull(), careersPath: rules.textOrNull(), newsletterPath: rules.textOrNull(), caseStudiesPath: rules.textOrNull(),
  newsroomPath: rules.textOrNull(), productsPath: rules.textOrNull(),
  ...shareShape,
});

/** The cookie box of a site: the same limits as the server's (consent.rs). */
export const consentSchema = y.object({
  enabled: y.boolean(),
  policyUrl: rules.textOrNull(1000).matches(NAV_URL, { message: 'Use a page of the site like /privacy, or a full web address', excludeEmptyString: true }),
  cookieDomain: rules.textOrNull(120).lowercase().matches(/^[a-z0-9.-]+\.[a-z]{2,}$/, { message: 'Use a domain like example.com', excludeEmptyString: true }),
  message: rules.textOrNull(400),
});

export const componentSchema = y.object({
  name: rules.text().required('Name the component'), key: key('A key is lowercase letters, digits and hyphens'), kind: y.string(),
  category: rules.textOrNull(), description: rules.textOrNull(10_000),
});

const pageShape = {
  title: rules.text(160).required('Give the page a title'),
  path: rules.text().lowercase().matches(SITE_PATH, 'A path looks like /about or /safety/tools: lowercase, no trailing slash'),
};
export const pageSchema = y.object(pageShape);

export const pageSettingsSchema = y.object({
  ...pageShape, ...shareShape, metaDescription: rules.textOrNull(170), canonicalUrl: webLink(), noindex: y.boolean(), showHeader: y.boolean(),
  showFooter: y.boolean(), inNavigation: y.boolean(), owner: rules.textOrNull(120), lastReviewed: rules.textOrNull(),
  /** Null until it is touched. */
  headHtml: y.string().nullable().defined(),
});

// ---- Design system ----

const TOKEN = /^--[a-z0-9-]{1,60}$/;
const FONT_FAMILY = /^[A-Za-z0-9][A-Za-z0-9 -]{0,79}$/;
const SAFE_CSS = /^[^;{}<>]*$/;
const FILE_LINK = /^(https:\/\/\S+|\/\S*)$/;

/** Code that does not break the page: what is wrong with it, with the line, is the message. */
const code = (problem: (text: string) => string | null) => y.string().default('')
  .test('code', 'Check this code', (text, { createError }) => { const message = problem(text); return !message || createError({ message }); });

/** The design system. Weights and stylesheet links are text in the form. */
export const designSchema = y.object({
  tokens: y.array(y.object({
    name: rules.text().matches(TOKEN, 'A token is a CSS variable like --color-primary'),
    value: rules.text(400).required('Give the token a value').matches(SAFE_CSS, 'A token value cannot contain ; { } < or >'),
    group: rules.text(),
  })).max(300, 'At most 300 tokens').default([]).test('once', 'This token is already defined', (tokens, { createError }) => {
    const again = tokens.findIndex((t, i) => TOKEN.test(t.name) && tokens.findIndex((o) => o.name === t.name) < i);
    return again < 0 || createError({ path: `tokens.${again}.name` });
  }),
  fonts: y.array(y.object({
    family: rules.text().matches(FONT_FAMILY, 'A font name is letters, digits, spaces and hyphens'),
    source: y.string<'google' | 'custom'>().defined(),
    weights: y.array(y.number().defined()).default([])
      .transform((_, typed: unknown) => String(typed).split(/[\s,]+/).filter(Boolean).map(Number).filter((n) => Number.isInteger(n))),
    italic: y.boolean().defined(), role: y.string().defined(), fallback: rules.text().matches(SAFE_CSS, 'A fallback cannot contain ; { } < or >'),
    url: rules.text(2000).when('source', { is: 'custom', then: (s) => s.matches(FILE_LINK, 'Use an https link') }),
  })).max(12, 'At most 12 fonts').default([]),
  fontUrls: listed(linesOf).max(10, 'At most 10 stylesheet links').test('links', 'Use an https link', (links) => links.every((u) => FILE_LINK.test(u))),
  baseCss: code(cssProblem),
});

export const siteCodeSchema = y.object({ headHtml: code(htmlProblem), bodyEndHtml: code(htmlProblem), css: code(cssProblem), js: y.string().default('') });
export const componentCodeSchema = y.object({ html: code(htmlProblem), css: code(cssProblem), js: y.string().default(''), live: y.boolean() });

// ---- Captions of videos ----

/** Lines a set of captions may have, and words a line (the server's captions.rs). */
export const CAPTION_LIMITS = { lines: 2000, chars: 200 } as const;
const seconds = y.number().typeError('Write the time in seconds, like 12.5').required('Write the time in seconds, like 12.5');

export const captionsSchema = y.object({
  cues: y.array(y.object({
    start: seconds.min(0, 'Start at 0 or later'),
    end: seconds.test('after', 'End after the start', function after(end) { return end > Number(this.parent.start); }),
    text: rules.text(CAPTION_LIMITS.chars).required('Write what is said'),
  })).max(CAPTION_LIMITS.lines, `Captions have at most ${CAPTION_LIMITS.lines} lines`)
    .test('order', 'Lines follow each other', function order(cues) {
      // Yup runs this only when there are lines, so `cues` is set.
      const at = cues!.findIndex((c, i) => i > 0 && Number(c.start) < Number(cues![i - 1]!.end));
      return at < 0 || this.createError({ path: `${this.path}[${at}].start`, message: 'Start after the line before ends' });
    }).required(),
});

export const makeCaptionsSchema = y.object({
  language: y.string().required('Choose a language'),
});
