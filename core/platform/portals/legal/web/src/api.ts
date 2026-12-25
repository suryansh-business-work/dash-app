/** The Legal portal's own API (`/api/o/:org/legal/...`) and the shapes it answers with. */
import { orgApi, request, type PortalRecord } from '@dashapp/platform-ui';

export const legalPath = (org: string) => `${orgApi(org)}/legal`;

/** One wording of a policy, oldest numbered 1; the live one is `isCurrent`. */
export type Wording = {
  id: string;
  versionNo: number;
  title: string;
  slug: string;
  content: string;
  contentHash: string;
  editedBy: string;
  /** Who published it, where that is known. */
  approvedBy?: string;
  createdAt: string;
  isCurrent: boolean;
};

export type Items = { items: PortalRecord[] };
export type PolicyHistory = { items: Wording[] };
export type Reach = { count: number; alreadyNotified: boolean; lastNotifiedAt: string | null; lastNotifiedCount: number | null };
export type Notified = { policy: PortalRecord; notified: number };
export type AcceptanceDetail = {
  acceptance: PortalRecord;
  policy: PortalRecord | null;
  acceptedVersion: Wording | null;
  isCurrent: boolean;
  /** The wording since then differs by small corrections only, so nothing is asked again. */
  stillCounts: boolean;
  policyHistory: Wording[];
  personAcceptances: PortalRecord[];
  outstanding: PortalRecord[];
  /** Other people who accepted the same wording: how many, and the first of them. */
  sameWordingCount: number;
  sameWording: PortalRecord[];
};
export type Band = 'low' | 'medium' | 'high' | 'critical';
/** One square of a heat map: how many open risks stand there. */
export type HeatCell = { likelihood: number; impact: number; count: number; band: Band };
/** What is past its day: how many, and the first of them. */
export type LateList = { count: number; items: Array<{ id: string; title: string; number: string; due: string; owner: string }> };
export type RiskOverviewData = {
  findings: LateList;
  risks: LateList;
  actions: LateList;
  before: HeatCell[];
  after: HeatCell[];
  /** `standard` is blank for audits without one. */
  audits: Array<{ standard: string; label: string; done: number; planned: number }>;
  lastReview: { id: string; title: string; heldOn: string; decisions: string; nextOn: string } | null;
};
/** A paper that can be signed or accepted. */
export type GroupPaper = { id: string; module: Signable; kind: 'document' | 'contract' | 'policy'; title: string };
export type PaperGroup = { id: string; version: number; name: string; description: string | null; papers: GroupPaper[] };
/** The groups, and every paper that one can hold. */
export type PaperGroups = { groups: PaperGroup[]; papers: GroupPaper[] };
/** What handing a group over sent, and what it left out and why. */
export type HandedOver = { asked: string[]; left: Array<{ title: string; why: string }> };
export type Officer = { officer: PortalRecord | null };

export type SignMethod = 'draw' | 'type' | 'upload';
/** Who signs, as the signing step collects it; `signature` is the uploaded image. */
export type SignatureInput = { fullName: string; designation: string; initials: string; method: SignMethod; signature: { id: string } };

/** What people can be asked to sign, or (a policy) to accept. */
export type Signable = 'documents' | 'contracts' | 'policies';
/** Who was asked to sign a record and what each person did. */
export type Standing = {
  signatories: Signatory[];
  requests: PortalRecord[];
  signed: boolean;
  fingerprint: string;
  methods: SignMethod[];
  expiryDays: number;
};
export type Person = { name: string; email: string; designation: string };
export type Asked = { asked: number; skipped: number; record: PortalRecord };

export type LegalSettings = {
  allowDraw: boolean; allowType: boolean; allowUpload: boolean;
  expiryDays: number; reminderDays: number; renewalDays: number;
  alertEmails: string[]; receipts: boolean;
  publicPages: boolean; publicGrievances: boolean; publicAppeals: boolean; publicRequests: boolean; publicReports: boolean;
  /** Reasons to report content that need details, besides "other". */
  detailsReasons: string[];
  /** Words and phrases a listing may not hold, sites it may link to, and whether the AI reads it too. */
  blockedWords: string[]; allowedDomains: string[]; checkWithAi: boolean;
};
/** What the automatic check of a listing text found. */
export type ContentFlag = { kind: 'phone' | 'email' | 'link' | 'payment' | 'word' | 'ai'; found: string; message: string };
export type ContentCheck = { ok: boolean; decision: 'clear' | 'warn'; flags: ContentFlag[]; ai: { state: 'off' | 'clear' | 'concern' | 'unavailable'; error?: string }; id?: string };
export type SettingsAnswer = { settings: LegalSettings; version: number | null; publicUrl: string };

export type Verdict = 'take-down' | 'keep';
/** A report of content, what happened to it, and the other reports about the same content. */
export type ReportDetail = {
  report: PortalRecord;
  history: Array<{ at: string; by: string; action: string; note: string }>;
  sameCount: number;
  same: Array<{ id: string; reportNo: string; reason: string; details: string; reporterName: string; status: string; createdAt: string }>;
  ownerTakenDown: number;
};
/** What a key of the organization's own app may ask. */
export type Opens = 'policies' | 'reports' | 'blocks';
export type ApiKey = { id: string; name: string; opens: Opens[]; ending: string; createdBy: string; createdAt: string; usedAt: string | null };
/** One type of document or policy, with the first hundred of them. */
export type TypeCount = { module: 'documents' | 'policies'; type: string; count: number; done: number; items: Array<{ id: string; title: string; number: string | null }> };

const post = <T>(path: string, body: unknown = {}) => request<T>(path, { method: 'POST', body });
const put = <T>(path: string, body: unknown) => request<T>(path, { method: 'PUT', body });
const id = encodeURIComponent;

export const api = {
  createDocument: (org: string, body: unknown) => post<PortalRecord>(`${legalPath(org)}/documents`, body),
  editDocument: (org: string, doc: string, body: unknown) => put<PortalRecord>(`${legalPath(org)}/documents/${id(doc)}`, body),
  setActive: (org: string, doc: string, active: boolean, version: number) =>
    post<PortalRecord>(`${legalPath(org)}/documents/${id(doc)}/active`, { active, version }),
  /** Deletes a document, contract, policy or template. */
  remove: (org: string, module: Signable | 'templates', record: PortalRecord) =>
    request<null>(`${legalPath(org)}/delete/${module}/${id(record.id)}?version=${record.version}`, { method: 'DELETE' }),
  cloneDocument: (org: string, doc: string) => post<PortalRecord>(`${legalPath(org)}/documents/${id(doc)}/clone`),
  documentVersions: (org: string, doc: string) => `${legalPath(org)}/documents/${id(doc)}/versions`,
  createContract: (org: string, body: unknown) => post<PortalRecord>(`${legalPath(org)}/contracts`, body),
  editContract: (org: string, contract: string, body: unknown) => put<PortalRecord>(`${legalPath(org)}/contracts/${id(contract)}`, body),
  archiveContract: (org: string, contract: string, version: number) =>
    post<PortalRecord>(`${legalPath(org)}/contracts/${id(contract)}/archive`, { version }),
  sign: (org: string, module: 'documents' | 'contracts', record: string, body: SignatureInput) =>
    post<PortalRecord>(`${legalPath(org)}/sign/${module}/${id(record)}`, body),
  createPolicy: (org: string, body: unknown) => post<PortalRecord>(`${legalPath(org)}/policies`, body),
  editPolicy: (org: string, policy: string, body: unknown) => put<Notified>(`${legalPath(org)}/policies/${id(policy)}`, body),
  policyVersions: (org: string, policy: string) => `${legalPath(org)}/policies/${id(policy)}/versions`,
  reach: (org: string, policy: string) => `${legalPath(org)}/policies/${id(policy)}/reach`,
  notify: (org: string, policy: string, summary: string) => post<Notified>(`${legalPath(org)}/policies/${id(policy)}/notify`, { summary }),
  accept: (org: string, body: unknown) => post<Items>(`${legalPath(org)}/acceptances`, body),
  acceptanceDetail: (org: string, acceptance: string) => `${legalPath(org)}/acceptances/${id(acceptance)}/detail`,
  officer: (org: string) => `${legalPath(org)}/grievance-officer`,
  saveOfficer: (org: string, body: unknown) => put<Officer>(`${legalPath(org)}/grievance-officer`, body),
  createGrievance: (org: string, body: unknown) => post<PortalRecord>(`${legalPath(org)}/grievances`, body),
  grievanceStatus: (org: string, grievance: string, body: unknown) => post<PortalRecord>(`${legalPath(org)}/grievances/${id(grievance)}/status`, body),
  createAppeal: (org: string, body: unknown) => post<PortalRecord>(`${legalPath(org)}/appeals`, body),
  decide: (org: string, appeal: string, decision: 'accept' | 'deny', note: string) =>
    post<PortalRecord>(`${legalPath(org)}/appeals/${id(appeal)}/decide`, { decision, note }),
  createReport: (org: string, body: unknown) => post<PortalRecord>(`${legalPath(org)}/reports`, body),
  reportDetail: (org: string, report: string) => `${legalPath(org)}/reports/${id(report)}/detail`,
  reviewReport: (org: string, report: string, body: { note: string; looking: boolean | null }) => post<PortalRecord>(`${legalPath(org)}/reports/${id(report)}/review`, body),
  decideReport: (org: string, report: string, body: unknown) => post<{ report: PortalRecord; closed: number }>(`${legalPath(org)}/reports/${id(report)}/verdict`, body),
  mailAboutReport: (org: string, report: string, body: unknown) => post<PortalRecord>(`${legalPath(org)}/reports/${id(report)}/mail`, body),
  types: (org: string) => `${legalPath(org)}/types`,
  riskOverview: (org: string) => `${legalPath(org)}/risk-overview`,
  groups: (org: string) => `${legalPath(org)}/paper-groups`,
  saveGroup: (org: string, group: PaperGroup | null, body: object) =>
    (group ? put<PortalRecord>(`${legalPath(org)}/paper-groups/${id(group.id)}`, { ...body, version: group.version }) : post<PortalRecord>(`${legalPath(org)}/paper-groups`, body)),
  deleteGroup: (org: string, group: string) => request<null>(`${legalPath(org)}/paper-groups/${id(group)}`, { method: 'DELETE' }),
  handGroup: (org: string, group: string, body: { person: Person; message: string }) => post<HandedOver>(`${legalPath(org)}/paper-groups/${id(group)}/hand`, body),
  keys: (org: string) => `${legalPath(org)}/api-keys`,
  makeKey: (org: string, body: unknown) => post<ApiKey & { key: string }>(`${legalPath(org)}/api-keys`, body),
  revokeKey: (org: string, key: string) => request<unknown>(`${legalPath(org)}/api-keys/${id(key)}`, { method: 'DELETE' }),
  standing: (org: string, module: Signable, record: string) => `${legalPath(org)}/${module}/${id(record)}/signing`,
  ask: (org: string, module: Signable, record: string, body: unknown) => post<Asked>(`${legalPath(org)}/${module}/${id(record)}/ask`, body),
  stopSigning: (org: string, module: Signable, record: string) => post<PortalRecord>(`${legalPath(org)}/${module}/${id(record)}/signing/stop`),
  remind: (org: string, signature: string) => post<PortalRecord>(`${legalPath(org)}/signature-requests/${id(signature)}/remind`),
  cancel: (org: string, signature: string) => post<PortalRecord>(`${legalPath(org)}/signature-requests/${id(signature)}/cancel`),
  share: (org: string, module: Signable, record: string, body: unknown) => post<{ sent: number }>(`${legalPath(org)}/${module}/${id(record)}/share`, body),
  pdf: (org: string, module: Signable, record: string) => `${legalPath(org)}/${module}/${id(record)}/pdf`,
  word: (org: string, module: Signable, record: string) => `${legalPath(org)}/${module}/${id(record)}/word`,
  attach: (org: string, module: Signable, record: PortalRecord, file: string | null) =>
    put<PortalRecord>(`${legalPath(org)}/${module}/${id(record.id)}/attachment`, { attachment: file ? { id: file } : null, version: record.version }),
  saveTemplate: (org: string, template: PortalRecord | null, body: object) =>
    template
      ? put<PortalRecord>(`${legalPath(org)}/templates/${id(template.id)}`, { ...body, version: template.version })
      : post<PortalRecord>(`${legalPath(org)}/templates`, body),
  useTemplate: (org: string, template: string, body: unknown) =>
    post<{ makes: 'document' | 'contract'; record: PortalRecord }>(`${legalPath(org)}/templates/${id(template)}/use`, body),
  createRequest: (org: string, body: unknown) => post<PortalRecord>(`${legalPath(org)}/requests`, body),
  changeRequest: (org: string, ask: PortalRecord, body: object) =>
    put<PortalRecord>(`${legalPath(org)}/requests/${id(ask.id)}`, { ...body, version: ask.version }),
  settings: (org: string) => `${legalPath(org)}/settings`,
  checkContent: (org: string, body: { subject: string; text: string }) => post<ContentCheck>(`${legalPath(org)}/content-check`, body),
  saveSettings: (org: string, settings: LegalSettings, version: number | null) => put<SettingsAnswer>(`${legalPath(org)}/settings`, { settings, version }),
};

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');
export const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

export type Signatory = { fullName: string; designation: string; initials: string; email: string; method?: string; signature?: string; signedAt?: string };

export const isSigned = (r: PortalRecord): boolean => r.values.signingStatus === 'signed';
