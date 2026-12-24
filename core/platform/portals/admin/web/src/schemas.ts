/**
 * The forms' rules: the same limits and messages the Admin server and the module definitions check, so a save they
 * would refuse is caught here first, under its field.
 */
import { rules, y } from '@dashapp/platform-ui';

const tooLong = (max: number) => `At most ${max} characters`;
export const HEX = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;
export const isHttpUrl = (v: string) => {
  try {
    const u = new URL(v);
    return (u.protocol === 'https:' || u.protocol === 'http:') && Boolean(u.hostname);
  } catch {
    return false;
  }
};
export const isEmail = (v: string) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(v) && v.length <= 254;

const text = (max: number, message = tooLong(max)) => y.string().trim().max(max, message).default('');
/** A test that lets an empty field pass. */
const filled = (passes: (v: string) => boolean) => (v: string | undefined) => !v || passes(v);
const colour = () => text(7, 'Use a hex colour like #5B3DF5').test('hex', 'Use a hex colour like #5B3DF5', filled((v) => HEX.test(v)));
const link = () => text(2000).test('link', 'Use a web address that starts with https://', filled(isHttpUrl));
const list = () => y.array(y.string().defined()).defined();
const ORDER = 'Use a whole number from 0 to 9999';
/** Left empty it is 0. */
const order = () => y.number().typeError(ORDER).integer(ORDER).min(0, ORDER).max(9999, ORDER).default(0);
/** Files as `UploadField` holds them. */
const pictures = () => y.array(y.mixed<{ id: string; name: string; mime: string; size: number }>().defined()).defined();

// ---- Roles ----

export const roleSchema = y.object({
  name: y.string().trim().required('Name the role').min(2, 'Name the role').max(80, tooLong(80)),
  key: y
    .string()
    .trim()
    .default('')
    .matches(/^[a-z0-9][a-z0-9_-]{0,59}$/, 'Use lower-case letters, digits, - and _ (start with a letter or digit)'),
  description: text(500),
  status: y.string().oneOf(['active', 'archived'] as const).required(),
});

/** "Finance approver" → "finance-approver". */
export const keyOf = (name: string) =>
  name
    .normalize('NFKD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 60);

// ---- Approvals ----

export const NOTES_MAX = 2000;
export const decisionSchema = y.object({
  decision: y.string().oneOf(['approve', 'deny'] as const).required(),
  notes: text(NOTES_MAX, 'Keep the notes under 2000 characters').when('decision', ([decision], schema) => (decision === 'deny' ? schema.required('Say why the request is denied') : schema)),
});

// ---- People ----

const WHY = 'Say why, in a few words';
const reason = () => y.string().trim().required(WHY).min(3, WHY).max(500, tooLong(500));
/** A reason nobody has to give. */
export const maybeReason = () => text(500);
/** Giving or taking points, with the reason the person reads. */
export const pointsSchema = y.object({ way: y.string().oneOf(['take', 'give'] as const).required(), points: rules.whole(1, 100), reason: reason() });
export const reasonSchema = y.object({ reason: reason() });
const SOMEONE = 'Enter an email address like name@example.com';
const someone = () => y.string().trim().lowercase().required(SOMEONE).test('email', SOMEONE, filled(isEmail));
const onePortal = () => list().min(1, 'Choose at least one portal');

/** Inviting someone, or giving a member other access: a plain member needs at least one portal. */
export const accessSchema = y.object({
  email: someone(),
  name: text(120),
  role: y.string().oneOf(['owner', 'admin', 'member'] as const).required(),
  portals: list().when('role', ([role], schema) => (role === 'member' ? onePortal() : schema)),
  reason: reason(),
});
export const askPortalsSchema = y.object({ portals: onePortal(), reason: reason() });
export const memberRolesSchema = y.object({ roles: list(), reason: reason() });
export const memberPlacesSchema = y.object({ places: list(), reason: reason() });

// ---- Categories ----

/** A name of the icon list, or the address of an image. */
const icon = () => text(1000, 'Icon must be 1000 characters or fewer').test('icon', 'Choose an icon, or use a web address that starts with https://', filled((v) => !v.includes(':') || isHttpUrl(v)));

export const GALLERY_MAX = 10;
export const categorySchema = y.object({
  name: y
    .string()
    .trim()
    .required('Name is required')
    .min(2, 'Name must be at least 2 characters')
    .max(80, 'Name must be 80 characters or fewer')
    .test('letters', 'Use at least one letter or digit', filled((v) => /[\p{L}\p{N}]/u.test(v))),
  description: text(2000, 'Description must be 2000 characters or fewer'),
  icon: icon(),
  iconDark: icon(),
  sortOrder: order(),
  active: y.boolean().defined(),
  image: pictures(),
  gallery: pictures().max(GALLERY_MAX, `Use at most ${GALLERY_MAX} images`),
});

// ---- Membership ----

const PRICE = 'Enter a price of 0 or more';
export const planSchema = y.object({
  name: y.string().trim().required('Name the plan').min(2, 'Name the plan').max(60, tooLong(60)),
  key: y.string().trim().default('').matches(/^[a-z0-9][a-z0-9_-]{0,39}$/, 'Use lower-case letters, digits, - and _ (up to 40)'),
  tagline: text(120),
  priceLabel: text(40),
  priceNote: text(80),
  price: y.number().typeError(PRICE).min(0, PRICE).nullable().default(null),
  billing: y.string().oneOf(['free', 'monthly', 'quarterly', 'yearly', 'one-time'] as const).required(),
  badgeLabel: text(30),
  accentColor: colour(),
  ctaLabel: text(30),
  sortOrder: order(),
  active: y.boolean().defined(),
});

/** `cells`: one per plan, in the order of the plans. */
export const benefitSchema = y.object({
  label: y.string().trim().required('Say what the benefit is').min(2, 'Say what the benefit is').max(120, tooLong(120)),
  group: y.string().trim().required('Name the group it belongs to').min(2, 'Name the group it belongs to').max(60, tooLong(60)),
  sortOrder: order(),
  active: y.boolean().defined(),
  cells: y.array(y.object({ plan: y.string().defined(), text: text(60) })).defined(),
});

/** Badge conditions: what earns the badge, and what each one needs. */
export const CONDITIONS: Record<string, { label: string; threshold?: string; needs?: 'role' | 'category' }> = {
  manual: { label: 'Given by an admin' },
  'profile-complete': { label: 'Completes their profile' },
  'tenure-days': { label: 'Days as a member', threshold: 'Days' },
  'records-created': { label: 'Records created', threshold: 'Records' },
  'role-granted': { label: 'Is given a role', needs: 'role' },
  'category-activity': { label: 'Activity in a category', threshold: 'Times', needs: 'category' },
};

const COUNT = 'Enter a whole number from 1 to 100000';
/** What a condition does not need is null. */
const needed = (what: 'role' | 'category', message: string) =>
  y.string().nullable().default(null).when('condition', ([condition], schema) => (CONDITIONS[condition as string]?.needs === what ? schema.required(message) : schema.transform(() => null)));
export const badgeSchema = y.object({
  title: y.string().trim().required('Name the badge').min(2, 'Name the badge').max(60, tooLong(60)),
  description: text(500),
  condition: y.string().oneOf(Object.keys(CONDITIONS)).required(),
  threshold: y.number().nullable().default(null).when('condition', ([condition], schema) => (CONDITIONS[condition as string]?.threshold ? rules.whole(1, 100000, COUNT) : schema.transform(() => null))),
  role: needed('role', 'Choose the role that earns it'),
  category: needed('category', 'Choose the category'),
  active: y.boolean().defined(),
  image: pictures(),
});

/** A badge someone gives by hand. */
export const giveSchema = y.object({ badge: y.string().required('Choose a badge'), email: y.string().required('Choose who gets it'), reason: reason() });

// ---- Service areas ----

export const pinSchema = y.object({ pin: y.string().trim().required('Type a PIN code').max(12, tooLong(12)) });
/** A zone as it is typed: its codes in one line. The server checks the codes. */
export const zonesSchema = y.object({ zones: y.array(y.object({ name: text(120), pins: y.string().default('') })).defined().max(200) });

// ---- Partners ----

export const partnerPeopleSchema = y.object({
  people: y.array(y.object({
    name: y.string().trim().required('Enter a name').max(120, tooLong(120)),
    role: text(120),
    email: text(254).lowercase().test('email', SOMEONE, filled(isEmail)),
    phone: text(30),
  })).defined().max(100),
});

// ---- Settings ----

/** The colours besides the main and the accent one: what each is called, and what it is for. */
export const TOKENS = {
  background: ['Page', 'Behind everything'],
  surface: ['Cards', 'Cards, dialogs and menus'],
  text: ['Text', 'Headings and text'],
  mutedText: ['Quiet text', 'Hints and labels'],
  border: ['Lines', 'Borders and dividers'],
  success: ['Good', 'Done, paid, active'],
  warning: ['Careful', 'Waiting, due soon'],
  danger: ['Bad', 'Errors and deleting'],
  info: ['Notes', 'Neutral notices'],
} as const;
export type Token = keyof typeof TOKENS;
export type TokenSet = Record<Token, string>;
/** The same nine colours for one theme; an empty one follows the app's own theme. */
const tokens = () => y.object(Object.fromEntries(Object.keys(TOKENS).map((key) => [key, colour()])) as Record<Token, ReturnType<typeof colour>>);

export const brandingSchema = y.object({
  appName: y.string().trim().required('App name is required').max(80, 'App name must be 80 characters or fewer'),
  tagline: text(120, 'Tagline must be 120 characters or fewer'),
  primaryColor: colour(),
  accentColor: colour(),
  primaryColorDark: colour(),
  accentColorDark: colour(),
  tokens: y.object({ light: tokens(), dark: tokens() }),
  colorMode: y.string().oneOf(['light', 'dark', 'system'] as const).required(),
  fontFamily: y.string().required(),
  supportEmail: text(254).test('email', 'Enter a valid email address', filled(isEmail)),
  supportPhone: text(40),
  website: link(),
  termsUrl: link(),
  privacyUrl: link(),
  emailFooter: text(2000),
  logo: pictures(),
  logoDark: pictures(),
  favicon: pictures(),
  loginBackground: pictures(),
  emailLogo: pictures(),
  appIcon: pictures(),
  appSplash: pictures(),
});

const format = (what: string) => {
  const say = `Use a ${what} pattern of letters and separators, up to 40 characters`;
  return y.string().trim().required(`Enter a ${what} format`).max(40, say).matches(/^[A-Za-z /.,:'-]+$/, { message: say, excludeEmptyString: true });
};

export const appSettingsSchema = y.object({
  dateFormat: format('date'),
  timeFormat: format('time'),
  timeZone: y.string().trim().required('Choose a time zone'),
  currency: y.string().trim().uppercase().default('').matches(/^[A-Z]{3}$/, 'Use a three-letter currency code like INR'),
  weekStart: y.string().oneOf(['monday', 'sunday', 'saturday'] as const).required(),
  minSignupAge: rules.whole(1, 120, 'Enter a whole number between 1 and 120'),
  openSignup: y.boolean().required(),
  truecallerSignup: y.boolean().required(),
  chatPortals: list(),
  appsPortals: list(),
  targetMembers: target(1_000_000),
  targetActive: target(100),
});

/** What the members dashboard compares with; an empty one is no target. */
function target(max: number) {
  const message = `Enter a whole number from 1 to ${max}`;
  return y.number().transform((v: number, typed: unknown) => (typed === '' ? null : v)).nullable().default(null).typeError(message).integer(message).min(1, message).max(max, message);
}

// ---- Email ----

export const emailSchema = y.object({
  email: y.string().trim().required('Enter an email address').test('email', 'Enter a valid email address', filled((v) => isEmail(v.toLowerCase()))),
});

// ---- A person's own addresses ----

const NUMBER = 'Write the number with its country code, like +91 98765 43210';
const PIN_LAT = 'Latitude is a number from -90 to 90.';
const PIN_LNG = 'Longitude is a number from -180 to 180.';
const POST = 'Use 2 to 12 letters or digits, like 226001 or SW1A 1AA.';
const within = (limit: number) => (v: string) => v.trim() !== '' && Number.isFinite(Number(v)) && Math.abs(Number(v)) <= limit;
const mustHave = (what: string) => y.string().trim().required(what).max(200, tooLong(200));

/** What the address form holds; the pin is typed as text and the page turns it into numbers. */
export const addressSchema = y.object({
  label: text(60),
  name: text(120),
  phone: text(30).test('phone', NUMBER, filled((v) => /^[+\d\s()-]+$/.test(v) && v.replace(/\D/g, '').length >= 8 && v.replace(/\D/g, '').length <= 15)),
  line1: mustHave('Write the house and street.'),
  line2: text(200),
  landmark: text(160),
  city: mustHave('Write the city.').max(120, tooLong(120)),
  state: text(120),
  postalCode: text(12, POST).test('post', POST, filled((v) => v.length >= 2 && /^[A-Za-z0-9 -]+$/.test(v))),
  country: text(80),
  lat: text(20).test('lat', PIN_LAT, filled(within(90))).test('both', 'Give both the latitude and the longitude, or neither.', function both(v) { return Boolean(v) === Boolean((this.parent as { lng?: string }).lng); }),
  lng: text(20).test('lng', PIN_LNG, filled(within(180))),
  placeId: text(200).test('place', 'This place id is not valid.', filled((v) => !/\s/.test(v))),
  isDefault: y.boolean().required(),
});
