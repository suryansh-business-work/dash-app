/**
 * The portal definition (`portals/<id>/portal.json`) and the HTTP API shapes, as described in core/platform/README.md.
 * Plain data only: the browser builds navigation, tables, boards, forms and charts from these.
 */

export type FieldType =
  | 'text' | 'longtext' | 'email' | 'phone' | 'url'
  | 'number' | 'currency' | 'date' | 'datetime'
  | 'select' | 'multiselect' | 'tags' | 'boolean'
  | 'ref' | 'file';

/** `hidden`: the organization no longer offers it; records that have it keep it. */
export type FieldOption = { value: string; label: string; hidden?: boolean };
/** Choices an organization may make its own; the options here are the ones it starts with. */
export type OptionList = { id: string; name: string; description: string; options: FieldOption[] };

export type Field = {
  key: string;
  label: string;
  type: FieldType;
  help?: string;
  required?: boolean;
  options?: FieldOption[];
  /** The portal's list (`optionLists`) the options come from; `options` are then extra ones of this field, before the list's. */
  optionList?: string;
  pattern?: string;
  patternMessage?: string;
  defaultValue?: string | number | boolean | string[];
  list?: boolean;
  search?: boolean;
  filter?: boolean;
  currency?: string;
  /** ref: the module of this portal the field links to. */
  module?: string;
  /** `ref`: the picker offers to make a missing record from its title. */
  addNew?: boolean;
  /** url: picking a person from the CRM fills the form and keeps here the address of their CRM record. */
  fromCrm?: boolean;
  /** file: accepted types (`image/*`, `application/pdf`, …); default images, PDF and office documents. */
  accept?: string[];
  /** file: the largest file in MB (default 10, at most 25). */
  maxSizeMb?: number;
  /** longtext: the most characters it takes (default 10 000). */
  maxLength?: number;
  /** file: a list of up to 10 files instead of one. */
  multiple?: boolean;
  /** Shown on the portal's own pages only: left out of the engine's MCP tools, workflows and file events. */
  private?: boolean;
  /** select: every choice shows at once (only fields an organization adds itself have it). */
  radio?: boolean;
};

/** A stored file, as a `file` field holds it (a list of them when the field is `multiple`). */
export type FileValue = { id: string; name: string; mime: string; size: number };

/** The record a `ref` field points at: its title (null when it no longer exists) and whether it was deleted. */
export type RefLink = { id: string; title: string | null; deleted: boolean };

export type SortDir = 'asc' | 'desc';
export type Sort = { field: string; dir: SortDir };

export type Module = {
  id: string;
  name: string;
  singular: string;
  description: string;
  titleField: string;
  boardField?: string;
  unique?: string[][];
  defaultSort: Sort;
  fields: Field[];
  /** An email field naming whose record it is: organization members see only their own. */
  owner?: string;
  /** `extension`: only the portal's own actions change these records; the generic screens show them read-only. */
  writes?: 'api' | 'extension';
  /** Organizations may add fields of their own to it. */
  ownFields?: boolean;
};

export type ValueFormat = 'number' | 'currency' | 'percent';

export type Filter = { field: string; op: 'eq' | 'ne' | 'in' | 'nin' | 'lte' | 'gte'; value: unknown };

export type Kpi = {
  id: string;
  label: string;
  module: string;
  kind: 'count' | 'sum' | 'ratio';
  field?: string;
  where?: Filter[];
  of?: Filter[];
  format: ValueFormat;
  hint: string;
  featured?: boolean;
};

export type Widget = {
  id: string;
  title: string;
  module: string;
  kind: 'group' | 'trend';
  field: string;
  sumField?: string;
  chart: 'bar' | 'line' | 'doughnut';
  description: string;
  featured?: boolean;
};

export type SectionKind = 'overview' | 'module' | 'members' | 'events' | 'activity' | 'lists' | 'custom';
/** `group`: the navigation heading the section sits under. */
/** `admin`: shown only to platform admins (the DashApp team). */
export type Section = { id: string; label: string; kind: SectionKind; module?: string; group?: string; admin?: boolean; /** The routes a custom page needs, so it can be given to a member alone. */ paths?: string[]; /** The count KPI of what waits on this page; the menu shows it. */ waiting?: string };
/** A guided tour (README "Guided tours"): `section` opens a page, `target` is the `data-tour` of the part a step is about. */
export type TourStep = { section?: string; target?: string; title: string; text: string };
export type Tour = { id: string; title: string; steps: TourStep[] };

export type PortalDefinition = {
  id: string;
  name: string;
  description: string;
  modules: Module[];
  optionLists?: OptionList[];
  kpis: Kpi[];
  widgets: Widget[];
  sections: Section[];
  subscribe?: string[];
  store?: 'audit' | 'stats';
  reactions?: unknown[];
  tours?: Tour[];
};

// ---- HTTP API ----

export type OrgRole = 'owner' | 'admin' | 'member';
/** What an organization changed: the lists it made its own, by id, and its currency. */
/** What an organization made its own: lists, currency, and the fields it added, by module. */
export type OrgSetup = { lists: Record<string, FieldOption[]>; currency: string; fields?: Record<string, Field[]> };
/** A language people can choose: its code (`hi`), and its name in English and in itself. */
export type Language = { code: string; name: string; nativeName: string; rtl: boolean };
/**
 * The languages of an organization and the one this person reads it in: `locale` is `chosen` while the organization
 * offers it, else its `default`. `version` names the approved texts ('' while there are none).
 */
export type SessionLanguages = {
  default: string; languages: Language[]; locale: string; chosen: string | null; version: string;
  dateFormat: string | null; timeFormat: string | null;
};
/** `setup`: null when the organization uses everything as defined. `i18n`: null while it set no language and no date format. */
export type SessionOrg = {
  slug: string; name: string; logo: string | null; role: OrgRole | 'manager'; portals: string[]; setup?: OrgSetup | null; i18n?: SessionLanguages | null;
  /** How far a member may go here; null for everyone without limits. */
  limits?: MemberLimits | null;
  /** How it looks; null until it chose something in the Admin portal. */
  brand?: Brand | null;
};
/** The colours of one mode that an organization may choose itself. */
export type BrandToken = 'background' | 'surface' | 'text' | 'mutedText' | 'border' | 'success' | 'warning' | 'danger' | 'info';
/** An organization's brand, from the Admin portal: texts and colours that were not chosen are "", pictures null. */
export type Brand = {
  name: string; tagline: string; emailFooter: string; supportEmail: string; supportPhone: string;
  primary: string; accent: string; primaryDark: string; accentDark: string;
  website: string; termsUrl: string; privacyUrl: string;
  /** The mode of people who chose none. */
  colorMode: 'light' | 'dark' | 'system';
  tokens: { light: Partial<Record<BrandToken, string>>; dark: Partial<Record<BrandToken, string>> };
  logo: string | null; logoDark: string | null; favicon: string | null; emailLogo: string | null;
};
/** `pages`: the ids of the sections they may open, null for all of them. */
export type MemberLimits = { readOnly: boolean; pages: string[] | null };
export type SessionApp = { id: string; name: string; group: string; summary: string; url: string };

/** Why a portal is closed: `mode` is `maintenance` or `coming-soon`; `message` may be ""; without `endsAt`, until somebody opens it. */
export type Closed = { mode: string; message: string; endsAt: string | null };

export type StoppedOrg = { slug: string; name: string; plan: string; ended: boolean; role: string };
export type Session = {
  user: { email: string; name: string; admin: boolean };
  /** `closed`: platform admins see why the portal is closed for everybody else; the others are not let in. */
  portal: { id: string; name: string; closed?: Closed | null };
  orgs: SessionOrg[];
  /** Organizations this person is in whose DashApp plan is over, or does not have this portal. */
  stopped?: StoppedOrg[];
  apps: SessionApp[];
  superadmin: { name: string; url: string };
  website: string;
  /** The bell with the notices of all portals is there (`shell/Bell.tsx`). */
  bell?: boolean;
  logout: string;
  /** The tours this person took or put away. */
  tours?: string[];
};

export type RecordValues = { [key: string]: unknown };

export type PortalRecord = {
  id: string;
  values: RecordValues;
  createdAt: string;
  updatedAt: string;
  createdBy: string;
  updatedBy: string;
  version: number;
  deletedAt: string | null;
  source: string | null;
  /** Per `ref` field with a value: the linked record's title. */
  refs?: Record<string, RefLink>;
};

export type RecordPage = { items: PortalRecord[]; total: number; page: number; pageSize: number };
export type BoardColumn = { value: string; label: string; total: number; items: PortalRecord[] };
export type Board = { columns: BoardColumn[] };

/** `value` is a fraction (0..1) when `format` is percent. */
export type KpiValue = { id: string; label: string; value: number | null; format: ValueFormat; currency?: string; hint: string };

/** Series values are fractions (0..1) when `format` is percent. */
export type ChartSpec = {
  id: string;
  title: string;
  description: string;
  type: 'bar' | 'line' | 'doughnut';
  axis: 'category' | 'date';
  labels: string[];
  series: Array<{ key: string; label: string; data: number[] }>;
  format: ValueFormat;
  currency?: string;
};

export type Summary = { kpis: KpiValue[]; charts: ChartSpec[] };
/** One list in its editor (`GET /api/o/:org/lists`). `version` 0: never changed. */
export type OrgListOption = { value: string; label: string; hidden: boolean; builtIn: boolean; used: number };
export type OrgList = {
  id: string; name: string; description: string; options: OrgListOption[]; fields: Array<{ module: string; field: string }>;
  version: number; updatedAt: string | null; updatedBy: string | null;
};
/** A field an organization added to a module, in its editor: `key` is '' until it is saved. */
export type OwnField = Pick<Field, 'key' | 'label' | 'type'> & Partial<Pick<Field, 'help' | 'options' | 'radio' | 'multiple' | 'list'>> & { hidden?: boolean; used?: number };
export type OwnFields = { module: string; name: string; fields: OwnField[]; version: number; updatedAt: string | null; updatedBy: string | null };
export type Member = { email: string; role: OrgRole; portals: string[] };
export type EventRow = { id: string; type: string; source: string; actor: string; occurredAt: string; title: string; data: unknown };
export type EventPage = { items: EventRow[]; total: number; page: number; pageSize: number };
export type Activity = { charts: ChartSpec[]; totals: Array<{ source: string; name: string; count: number }> };

export const PAGE_SIZES = [10, 25, 50, 100] as const;
