/**
 * The SDUI format (schema 1), shared with the Rust builders (core/platform/sdui/rust) and the Kotlin runtime
 * (core/platform/sdui/kotlin). A screen is a tree of nodes; actions run on clicks and on server signals; state
 * signals hold what the person typed or picked.
 */

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
export type JsonObject = { [key: string]: Json };

export const SCHEMA_VERSION = 1;
export const SIGNAL_REF = '$signal:';
export const EVENT_REF = '$event';

export type Tone = 'neutral' | 'accent' | 'info' | 'success' | 'warning' | 'error';

export type Condition = {
  signal?: string;
  op?: 'truthy' | 'falsy' | 'eq' | 'ne' | 'in' | 'empty' | 'notEmpty';
  value?: Json;
  all?: Condition[];
  any?: Condition[];
  not?: Condition;
};

export type Action =
  | { type: 'navigate'; route: string }
  | { type: 'back' }
  | { type: 'reload' }
  | {
      type: 'request';
      method: 'GET' | 'POST' | 'PUT' | 'DELETE';
      url: string;
      body?: Json;
      busy?: string;
      errors?: string;
      into?: string;
      onSuccess?: Action[];
      onError?: Action[];
    }
  | { type: 'emit'; signal: string; value?: Json }
  | { type: 'set'; signal: string; value?: Json }
  | { type: 'toast'; text: string; tone: Tone }
  | { type: 'openUrl'; url: string }
  | { type: 'share'; text: string; url: string }
  | { type: 'switchOrg'; org: string }
  | { type: 'confirm'; title: string; text?: string; confirmLabel: string; then?: Action[] };

/** A node: `type` plus the props of that type, `children`, `visibleWhen` and `enabledWhen`. */
export type Node = {
  type: string;
  id?: string;
  children?: Node[];
  visibleWhen?: Condition;
  enabledWhen?: Condition;
  [prop: string]: unknown;
};

export type Screen = {
  schema: number;
  id: string;
  title: string;
  state?: Record<string, Json>;
  root: Node;
  on?: Record<string, Action[]>;
  /** Seconds after which the screen loads itself again. */
  refresh?: number;
};

export type Badge = { text: string; tone: Tone };
export type ListItem = {
  id: string;
  title: string;
  /** A small picture before the title; it only decorates. */
  image?: string;
  subtitle?: string;
  meta?: string[];
  badge?: Badge;
  progress?: number;
  trailing?: string;
  onClick?: Action[];
};
export type ListPage = { items: ListItem[]; total: number; page: number; pageSize: number };

export type ChatMessage = { id: string; body: string; authorName: string; role: string; mine: boolean; at: string };
export type ChatThread = { messages: ChatMessage[]; canSend: boolean };

export type NavItem = { id: string; label: string; route: string; icon?: string; badge?: number | null };
export type Nav = { items: NavItem[]; signalsUrl: string };

export type ServerSignal = { name: string; data?: Json };
export type SignalBatch = { cursor: string; items: ServerSignal[] };

export const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** A screen answer, checked enough to render: anything else is a server bug shown as an error. */
export function parseScreen(value: unknown): Screen {
  if (!isObject(value) || value.schema !== SCHEMA_VERSION || !isObject(value.root) || typeof value.root.type !== 'string') {
    throw new Error('This page could not be read.');
  }
  return value as unknown as Screen;
}
