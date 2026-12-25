/** Shapes of the integrations API (portals/integrations/server/src/routes.rs). */

export type CategoryId =
  | 'whatsapp'
  | 'sms'
  | 'voice'
  | 'email'
  | 'social'
  | 'maps'
  | 'chat'
  | 'storage'
  | 'store'
  | 'code'
  | 'domains'
  | 'analytics'
  | 'ai'
  | 'search'
  | 'verify'
  | 'push'
  | 'shipping'
  | 'login'
  | 'speech'
  | 'stock'
  | 'kyc'
  | 'calendar'
  | 'payments'
  | 'data';
export type AuthKind = 'key' | 'oauth' | 'none';

/** A tab: related slots, like Communications (team chat, email, SMS, WhatsApp, calls). */
export type Group = { id: string; name: string; summary: string; slots: string[] };
/** What one connection is used for. Each slot has at most one default, and only the default sends. */
export type Slot = { id: string; name: string; summary: string };

export type ProviderField = {
  key: string;
  label: string;
  secret: boolean;
  required: boolean;
  help?: string;
  type?: 'url' | 'select' | 'number' | 'email' | 'phone' | 'host' | 'json';
  options?: string[];
  default?: string;
  placeholder?: string;
  pattern?: string;
};

/** What a provider can do besides sending: take incoming messages, report deliveries, list templates, tell its credit or calls, check codes, show its
 * Slack workspace, WhatsApp number or models, price messages and parcels, read an inbox, and say what became of one when asked. */
export type Ability = 'messages' | 'reports' | 'templates' | 'balance' | 'records' | 'code' | 'slack' | 'number' | 'costs' | 'status' | 'models' | 'rates' | 'mail' | 'social' | 'pages' | 'hooks';

/** A Page a Facebook or LinkedIn connection may post as. */
export type SocialPage = { id: string; name: string; chosen: boolean };

export type Provider = {
  id: string;
  name: string;
  category: CategoryId;
  /** The slot it fills; its category when absent. */
  slot?: string;
  color: string;
  icon: string | null;
  monogram?: string;
  auth: AuthKind;
  summary: string;
  docs: string;
  fields: ProviderField[];
  setup?: string[];
  can?: Ability[];
};

export type Registry = { redirectPath: string; redirectUri: string; groups: Group[]; slots: Slot[]; providers: Provider[] };

export const slotOf = (p: Provider): string => p.slot ?? p.category;

export type ConnectionStatus = 'connected' | 'needs-authorization' | 'error';

export type Connection = {
  id: string;
  provider: string;
  slot: string;
  name: string;
  config: Record<string, string>;
  secretKeys: string[];
  portals: string[];
  notes?: string;
  /** The credit last read from the provider. */
  balance?: { amount: number; currency: string; low: boolean; at: number | null } | null;
  /** The WhatsApp templates last read from the provider. */
  templates?: { count: number; at: number | null; error: string | null } | null;
  /** How its inbox was last read; nothing while reading is off. */
  mail?: { at: number | null; told: number | null; error: string | null } | null;
  social?: { at: number | null; told: number | null; error: string | null } | null;
  /** Gmail only: whether email warm-up is switched on, and whether Google has given the permission to change mail. */
  warmup?: { on: boolean; granted: boolean } | null;
  isDefault: boolean;
  /** Switched off, nothing sends through it, even as the default. */
  active: boolean;
  /** The default of its slot, switched on and working: what the portals use. */
  inUse: boolean;
  status: ConnectionStatus;
  statusMessage: string | null;
  account: Record<string, unknown> | null;
  tokenExpiresAt: number | null;
  lastTest: { ok: boolean; message: string; at: string | number | { $date: unknown } } | null;
  createdAt: number | null;
  version: number;
  readable: boolean;
};

/** `manages`: the slots the person may change, owners and admins all of them, a named member those of their group. */
export type ConnectionList = { connections: Connection[]; canManage: boolean; manages?: string[] };

/** What the organization decided about who manages which group of connections. */
export type Access = {
  canManage: boolean;
  stepUp: boolean;
  manages: string[];
  groups: string[];
  /** Group id to the emails named for it (owners and admins only see it). */
  delegates?: Record<string, string[]>;
  members?: { email: string }[];
};

export type DnsRecord = { id: string; type: string; name: string; content: string; ttl: number; proxied: boolean | null; priority: number | null };
export type DnsPreview = { dryRun: true; domain: string; action: 'create' | 'update' | 'delete'; before: DnsRecord | null; after?: DnsRecord };

export type VobizApp = { id: string; name: string; answerUrl: string; answerMethod: string; hangupUrl: string; fallbackUrl: string; publicUri: boolean; numbers: string[] };
export type VobizNumber = { number: string; appId: string | null; appName: string | null };
export type AgentClient = { platform: string; registered: boolean; error: string; lastSeenAt: number };
export type Agent = { email: string; role: string; enabled: boolean; callerId: string; identity: string; clients: AgentClient[] };

/** One entry of the Test log. */
export type TestEntry = {
  id: string;
  createdAt: string;
  values: { connection: string; provider: string; result: 'passed' | 'failed'; message: string; durationMs: number; testedBy: string };
};

/** One thing to look at, worst first; `action` is the button that helps. */
export type AttentionItem = {
  connection: string;
  name: string;
  provider: string;
  slot: string;
  reason: string;
  level: 'error' | 'warning';
  text: string;
  action: 'on' | 'authorize' | 'test' | 'balance' | 'diagnostics' | 'models';
  isDefault: boolean;
};

/** What carriers ask for a parcel. */
export type ShippingRates = {
  currency: string;
  fromPostcode: string;
  toPostcode: string;
  rates: { courier: string; name: string; price: number; days: number | null; cod: boolean; recommended: boolean }[];
};

/** What the courier just said of a parcel; `steps`, newest first, only when it was asked where it is. */
export type ParcelNews = Record<string, unknown> & { steps?: { at: string; text: string; place: string }[] };

export type Check = { id: string; state: 'ok' | 'warn' | 'bad' | 'info'; label: string; detail: string; at?: string | null };

export type WebhookResult = 'handled' | 'unknown' | 'ignored' | 'off' | 'failed' | 'refused' | 'unreadable';

/** One post of a provider. Phone numbers and addresses are shortened, and the body is never shown. */
export type WebhookEntry = {
  id: string;
  at: number;
  signature: 'ok' | 'unchecked' | 'bad';
  result: WebhookResult;
  error: string;
  messages: number;
  reports: number;
  matched: number;
  unknown: number;
  size: number;
  /** How often the provider posted the same thing. */
  times: number;
  replays: number;
  items: { what: 'message' | 'report' | 'payment' | 'comment' | 'mention' | 'account'; reference: string; state: string; who: string }[];
  replayable: boolean;
};

/** One request to a provider, without its keys, numbers or body. */
export type CallEntry = {
  id: string;
  purpose: string;
  method: string;
  host: string;
  path: string;
  error: string;
  status: number | null;
  millis: number;
  ok: boolean;
  at: number;
};

/** A phone call in the provider's own records. */
export type CallRecord = {
  id: string;
  from: string;
  to: string;
  direction: string;
  status: string;
  seconds: number;
  cost: number | null;
  currency: string;
  at: string;
};

/** What the Slack bot may do and the channels it sees. */
export type SlackWorkspace = {
  team: string;
  bot: string;
  permissions: { scope: string; what: string; needed: boolean; granted: boolean }[];
  channels: { id: string; name: string; private: boolean; joined: boolean; people: number | null }[];
  more: boolean;
  defaultChannel: string;
};

/** A model a key can use. Prices are dollars for a million tokens, where the provider tells them. */
export type AiModel = { id: string; name: string; reads: number | null; input: number | null; output: number | null; ends: string | null; warning: string };

/** A model kept in the catalogue, read once a day. Prices are dollars for a million tokens. */
export type CatalogueModel = {
  id: string;
  name: string;
  model: string;
  provider: string;
  connection: string;
  connectionName: string;
  kind: 'text' | 'image' | 'audio' | 'video' | 'embedding' | 'moderation' | 'other';
  status: 'available' | 'ending' | 'ended' | 'gone';
  warning: string | null;
  dear: boolean | null;
  priceIn: number | null;
  priceOut: number | null;
  priceSource: 'provider' | 'list' | 'own' | null;
  ends: string | null;
  replacement: string | null;
  contextTokens: number | null;
  vision: boolean | null;
  reasoning: boolean | null;
  ownPriceIn: number | null;
  ownPriceOut: number | null;
  ownEnds: string | null;
};
/** A kind of question with the model that answers it; none is the one of chat, or of the default connection. */
export type AiTask = { task: string; kind: string; name: string; help: string; connection: string; model: string; features: string[]; warning: string };
export type AiCatalogue = {
  models: CatalogueModel[];
  connections: { id: string; name: string; provider: string; model: string; isDefault: boolean; active: boolean; status: ConnectionStatus; at: string | null; count: number; error: string }[];
  limits: { dearInput: number | null; dearOutput: number | null; warnDays: number };
  defaults: AiTask[];
  canManage: boolean;
};

export type MessageCost = { category: string; price: number; count: number; total: number; currency: string; rate: string };

/** What a portal sends through in one slot; `kept`: chosen for it, not just the default. */
export type SlotUse = { slot: string; connection: string | null; name: string; kept: boolean; problem: string | null };
export type PortalUse = { id: string; name: string; slots: SlotUse[] };

export type MapConfig =
  | { kind: 'google'; key: string; mapId: string }
  | { kind: 'leaflet'; tileUrl: string; attribution: string }
  | { kind: 'mapbox'; token: string; style: string };
