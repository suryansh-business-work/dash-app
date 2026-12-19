/**
 * Portal types. Plain data only, so the browser and the server share one definition (like the integration catalog).
 *
 * A portal (CRM, Tech, Marketing, …) is declared once as data: its modules (record collections with typed fields),
 * KPIs, chart widgets, integrations and page sections. The server builds MongoDB collections, validators, indexes,
 * queries and aggregations from it; the browser builds navigation, tables, boards, forms and charts from it.
 */

export type FieldType =
  | 'text' | 'longtext' | 'email' | 'phone' | 'url'
  | 'number' | 'currency' | 'date' | 'datetime'
  | 'select' | 'multiselect' | 'tags' | 'boolean' | 'secret';

export const FIELD_TYPES: readonly FieldType[] = [
  'text', 'longtext', 'email', 'phone', 'url', 'number', 'currency', 'date', 'datetime', 'select', 'multiselect', 'tags', 'boolean', 'secret',
];

/** Types a user may add as a custom field. Secrets are reserved for built-in fields. */
export const CUSTOM_FIELD_TYPES: readonly FieldType[] = FIELD_TYPES.filter((type) => type !== 'secret');

export type FieldOption = { value: string; label: string };

export type ModuleField = {
  key: string;
  label: string;
  type: FieldType;
  help?: string;
  required?: boolean;
  options?: FieldOption[];
  /** Regular expression source the value must match (text fields). */
  pattern?: string;
  patternMessage?: string;
  defaultValue?: string | number | boolean | string[];
  /** Shown as a table column and on board cards. */
  list?: boolean;
  /** Matched by the search box. */
  search?: boolean;
  /** Offered as a filter and indexed (select, multiselect, boolean). */
  filter?: boolean;
  /** ISO 4217 code for currency fields. */
  currency?: string;
  /** Added by a user for one app (not part of the built-in definition). */
  custom?: boolean;
};

/** `$today` is replaced with the viewer's date (YYYY-MM-DD in their time zone). */
export type Filter = { field: string; op: 'eq' | 'ne' | 'in' | 'nin' | 'lte' | 'gte'; value: string | number | boolean | string[] };

export type ValueFormat = 'number' | 'currency' | 'percent';

export type KpiSpec = {
  id: string;
  label: string;
  module: string;
  /** count: matching records. sum: total of `field`. ratio: count(where) ÷ count(of). */
  kind: 'count' | 'sum' | 'ratio';
  field?: string;
  where?: Filter[];
  of?: Filter[];
  format: ValueFormat;
  hint: string;
  /** Also shown on the app overview. */
  featured?: boolean;
};

export type WidgetSpec = {
  id: string;
  title: string;
  module: string;
  /** group: records per option of a select field (or the sum of `sumField`). trend: records per day. */
  kind: 'group' | 'trend';
  field: string;
  sumField?: string;
  chart: 'bar' | 'line' | 'doughnut';
  description: string;
  featured?: boolean;
};

export type ModuleDef = {
  /** Also the MongoDB collection name. Unique across all portals. */
  id: string;
  name: string;
  singular: string;
  description: string;
  fields: ModuleField[];
  titleField: string;
  /** Select field whose options become board columns. */
  boardField?: string;
  /** Field sets that must be unique among records that are not deleted. */
  unique?: string[][];
  defaultSort: { field: string; dir: 'asc' | 'desc' };
  /** Users may add fields and edit options for this app. */
  customizable: boolean;
};

export type SectionKind = 'overview' | 'module' | 'integrations' | 'environment' | 'dns' | 'databases' | 'store-analytics' | 'settings';
export type SectionDef = { id: string; label: string; kind: SectionKind; module?: string; description?: string };

export type PortalDef = {
  id: string;
  name: string;
  /** Icon key, mapped to an MUI icon in the browser. */
  icon: string;
  tagline: string;
  description: string;
  /** Integration catalog ids this portal manages. */
  integrations: string[];
  modules: ModuleDef[];
  kpis: KpiSpec[];
  widgets: WidgetSpec[];
  sections: SectionDef[];
};

/** Framework-free chart description (standards/ANALYTICS.md): the browser maps it to Chart.js. */
export type ChartSpec = {
  id: string;
  title: string;
  description: string;
  type: 'bar' | 'line' | 'doughnut';
  /** date labels are YYYY-MM-DD and formatted in the viewer's locale. */
  axis: 'category' | 'date';
  labels: string[];
  series: Array<{ key: string; label: string; data: number[] }>;
  format: ValueFormat;
  currency?: string;
  stacked?: boolean;
  horizontal?: boolean;
  /** Status charts colour series by meaning (good, warning, critical, neutral) instead of categorical order. */
  status?: boolean;
  /** Extra context under the chart. The takeaway sentence is written in the browser, in the viewer's locale. */
  note?: string;
};

export type KpiValue = { id: string; label: string; value: number | null; format: ValueFormat; currency?: string; hint: string };

/** Fields every record has; custom field keys may not use these names. */
export const SYSTEM_KEYS = ['_id', 'id', 'createdAt', 'updatedAt', 'createdBy', 'updatedBy', 'version', 'deletedAt', 'values'] as const;

export function isChoice(field: ModuleField): boolean {
  return field.type === 'select' || field.type === 'multiselect';
}

export function isArrayField(field: ModuleField): boolean {
  return field.type === 'multiselect' || field.type === 'tags';
}

export function optionLabel(field: ModuleField, value: string): string {
  return field.options?.find((option) => option.value === value)?.label ?? value;
}

/** Per-app changes to one module: extra fields, and edited options for built-in select fields (for example CRM stages). */
export type ModuleCustomization = { fields: ModuleField[]; options: Record<string, FieldOption[]> };
export const EMPTY_CUSTOMIZATION: ModuleCustomization = { fields: [], options: {} };
