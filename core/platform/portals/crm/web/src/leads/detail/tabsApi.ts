/**
 * Calls and shapes of the reminders calendar and the lead page's further tabs: reminders, Logos & Images, Ask AI,
 * social chats, form responses, surveys and website pages (`/api/o/:org/crm/…`).
 */
import { orgApi, request } from '@dashapp/platform-ui';
import type { SurveyQuestion } from '@dashapp/platform-ui';
import { crmPath } from '../../api.ts';

const enc = encodeURIComponent;
const lead = (org: string, id: string) => `${crmPath(org)}/leads/${enc(id)}`;

// ---- Reminders ----

export type Reminder = {
  id: string;
  kind: 'reminder';
  entityType: string;
  lead: string | null;
  leadName: string | null;
  title: string;
  dueAt: string;
  notes: string;
  status: 'pending' | 'done';
  assignedTo: string;
  createdBy: string;
  createdAt: string;
  updatedAt: string;
  version: number;
};
export type FollowUp = { id: string; kind: 'followup'; entityType: string; lead: string; leadName: string; title: string; dueAt: string; status: 'pending' };
export type CalendarItem = Reminder | FollowUp;
export type ReminderFilter = { from?: string; to?: string; status?: string; entityType?: string; lead?: string };
export type ReminderInput = { title?: string; dueAt?: string; notes?: string; lead?: string | null; status?: string; assignedTo?: string };

export function reminderQuery(f: ReminderFilter): string {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(f)) if (v) p.set(k, v);
  const s = p.toString();
  return s ? `?${s}` : '';
}
export const calendarPath = (org: string, f: ReminderFilter) => `${crmPath(org)}/calendar${reminderQuery(f)}`;
export const remindersPath = (org: string, f: ReminderFilter) => `${crmPath(org)}/reminders${reminderQuery(f)}`;
export const addReminder = (org: string, input: ReminderInput) => request<Reminder>(`${crmPath(org)}/reminders`, { method: 'POST', body: input });
export const changeReminder = (org: string, id: string, input: ReminderInput) => request<Reminder>(`${crmPath(org)}/reminders/${enc(id)}`, { method: 'PUT', body: input });
export const toggleReminder = (org: string, id: string) => request<Reminder>(`${crmPath(org)}/reminders/${enc(id)}/toggle`, { method: 'POST', body: {} });
export const deleteReminder = (org: string, id: string) => request<{ ok: boolean }>(`${crmPath(org)}/reminders/${enc(id)}`, { method: 'DELETE' });

// ---- Logos & Images (engine media routes for files; CRM route for the list and links) ----

export type MediaItem = { id: string; group: string; name: string; url: string; file: { id: string; name: string; mime: string; size: number }; createdBy: string; createdAt: string };
export type MediaGroup = { id: 'logo' | 'image' | string; label: string; max: number; items: MediaItem[] };
export const mediaPath = (org: string, id: string) => `${lead(org, id)}/media`;
const engineMedia = (org: string, id: string) => `${orgApi(org)}/media/leads/${enc(id)}`;
export const engineUploadPath = (org: string, id: string, group: string, name: string) =>
  `${engineMedia(org, id)}/upload?${new URLSearchParams({ group, name }).toString()}`;
export const engineReplacePath = (org: string, id: string, item: string) => `${engineMedia(org, id)}/${enc(item)}/replace`;
export const changeMedia = (org: string, id: string, item: string, change: { name?: string; group?: string }) =>
  request<MediaItem>(`${mediaPath(org, id)}/${enc(item)}`, { method: 'PUT', body: change });
export const deleteMedia = (org: string, id: string, item: string) => request<{ ok: boolean }>(`${mediaPath(org, id)}/${enc(item)}`, { method: 'DELETE' });

/** Sends one image with progress (multipart, XMLHttpRequest so progress can be reported). */
export function sendImage(path: string, file: File, onProgress: (fraction: number) => void): Promise<unknown> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('POST', path);
    xhr.setRequestHeader('accept', 'application/json');
    xhr.setRequestHeader('x-portal-request', '1');
    xhr.upload.onprogress = (e) => { if (e.lengthComputable && e.total > 0) onProgress(e.loaded / e.total); };
    xhr.onload = () => {
      let data: unknown = null;
      try { data = xhr.responseText ? JSON.parse(xhr.responseText) : null; } catch { data = null; }
      if (xhr.status >= 200 && xhr.status < 300) { onProgress(1); resolve(data); return; }
      const d = data as { error?: string; message?: string; fields?: Record<string, string> } | null;
      reject(new Error(d?.fields?.file ?? d?.error ?? d?.message ?? (xhr.status === 413 ? 'This file is too large.' : 'The upload failed.')));
    };
    xhr.onerror = () => reject(new Error('The upload failed. Check your connection and try again.'));
    const form = new FormData();
    form.append('file', file, file.name);
    xhr.send(form);
  });
}

// ---- Ask AI ----

export type AiActionType = 'EMAIL_DRAFT' | 'CREATE_REMINDER' | 'UPDATE_REMINDER';
export type AiAction = {
  id: string;
  type: AiActionType;
  status: 'PROPOSED' | 'DONE' | 'DISMISSED';
  payload: { to?: string; subject?: string; body?: string; title?: string; dueAt?: string; notes?: string; reminderId?: string; status?: string };
  resultMessage: string | null;
};
export type AiMessage = { id: string; role: 'USER' | 'ASSISTANT'; content: string; actions: AiAction[]; createdAt: string };
export type AiSourceStat = { key: string; label: string; rows: number; available: number; chars: number; trimmed: boolean };
export type AiContext = { leadName: string; leadType: string; tokens: number; bytes: number; sources: number; stats: AiSourceStat[] };
export const aiPath = (org: string, id: string) => `${lead(org, id)}/ai`;
export const aiContextPath = (org: string, id: string) => `${lead(org, id)}/ai/context`;
export const askAi = (org: string, id: string, message: string) =>
  request<{ message: AiMessage; messages: AiMessage[]; context: AiContext }>(aiPath(org, id), { method: 'POST', body: { message } });
export const clearAi = (org: string, id: string) => request<{ ok: boolean }>(aiPath(org, id), { method: 'DELETE' });
export const setAiAction = (org: string, id: string, message: string, action: string, status: 'DONE' | 'DISMISSED', resultMessage?: string) =>
  request<AiAction>(`${aiPath(org, id)}/${enc(message)}/actions/${enc(action)}`, { method: 'POST', body: { status, resultMessage } });

// ---- Social chats and form responses ----

export type ChatLabel = 'HOT_LEAD' | 'INTERESTED' | 'SUPPORT' | 'COMPLAINT' | 'GENERAL' | 'SPAM';
export type SocialThread = {
  id: string; network: string; account: string; participant: string; participantHandle: string; lastMessage: string;
  lastAt: string | null; messages: number; label: ChatLabel; score: number | null; matchedOn: string[];
  /** DONE when the AI read the latest message; PENDING until then (the label is the last AI one, or the inbox's). */
  aiStatus?: 'DONE' | 'PENDING'; aiReason?: string; aiSentiment?: string; aiFlagged?: boolean; aiSeverity?: string | null;
};
/** What Marketing said when it passed a chat of theirs on as this lead. */
export type PassedChat = { network: string; handle: string; name: string; need: string; score: number | null; interest: string; by: string; at: string };
export type SocialMessage = { id: string; fromUs: boolean; text: string; at: string | null; by?: string; label?: ChatLabel; status: string };
export type SocialThreadDetail = { id: string; network: string; account: string; participant: string; participantHandle: string; label: ChatLabel; score: number | null; messages: SocialMessage[] };
export const socialPath = (org: string, id: string) => `${lead(org, id)}/social`;
export const scoreSocialChats = (org: string, id: string, force = false) =>
  request<{ threads: SocialThread[]; scored: number }>(`${lead(org, id)}/social/score`, { method: 'POST', body: { force } });
export const socialThreadPath = (org: string, id: string, thread: string) => `${lead(org, id)}/social/${enc(thread)}`;
export type FormResponse = { id: string; name: string; email: string; phone: string; company: string; subject: string; formType: string; message: string; pageUrl: string; status: string; receivedAt: string | null };
export const formResponsesPath = (org: string, id: string) => `${lead(org, id)}/form-responses`;

// ---- Surveys ----

export type SurveyQuestionDef = { qid: string; type: 'SECTION' | 'TEXT' | 'TEXTAREA' | 'EMAIL' | 'PHONE' | 'NUMBER' | 'DATE' | 'MCQ' | 'DROPDOWN' | 'YESNO' | 'RATING' | 'NPS'; label: string; help: string; required: boolean; multi: boolean; options: string[]; pictures?: string[]; placeholder?: string; min?: number | null; max?: number | null };
export type StepperSection = { key: string; title: string; questions: Array<{ key: string; label: string; kind: SurveyQuestion['kind']; required: boolean; options: string[]; pictures?: string[]; hint: string | null; placeholder?: string; min?: number | null; max?: number | null }> };
/** What is around the questions: the bar of how much is answered, and the page after sending. */
export type SurveyFrame = { progress?: boolean; thanksTitle?: string; thanksButton?: string; thanksLink?: string };
/** The survey's link for everybody. */
export type SurveyShare = { state: 'none' | 'live' | 'closed'; mode: 'anonymous' | 'verified'; thanks: string; closesOn?: string; maxAnswers?: number | null; url: string | null; sharedAt: string | null; closedAt: string | null };
export type Survey = { id: string; title: string; description: string; category: string; subCategory: string; active: boolean; cover?: string; questions: SurveyQuestionDef[]; sections: StepperSection[]; createdAt: string | null; updatedAt: string | null; share?: SurveyShare } & SurveyFrame;
export type SurveyInput = { title: string; description: string; category: string; subCategory: string; active: boolean; cover: string; questions: SurveyQuestionDef[] } & Required<SurveyFrame>;
export type SurveyEntry = {
  id: string; lead: string; survey: string; surveyTitle: string; source: 'MANUAL' | 'LINK' | 'APP' | 'OPEN'; status: 'pending' | 'filled' | 'revoked';
  link: string | null; answers: Record<string, string | string[]>; generatedBy: string; generatedAt: string | null;
  submittedBy: string | null; submittedAt: string | null; revokedAt: string | null;
};
export type LeadSurveys = { surveys: Survey[]; suggested: string | null; leadType: string; category: string; entries: SurveyEntry[] };
export const leadSurveysPath = (org: string, id: string) => `${lead(org, id)}/surveys`;
export const saveSurveyResponse = (org: string, id: string, survey: string, answers: Record<string, string | string[]>, entry?: string) =>
  request<SurveyEntry>(leadSurveysPath(org, id), { method: 'POST', body: { survey, entry, answers } });
export const createSurveyLink = (org: string, id: string, survey: string) =>
  request<{ entry: SurveyEntry; url: string }>(`${leadSurveysPath(org, id)}/link`, { method: 'POST', body: { survey } });
export const revokeSurveyLink = (org: string, entry: string) => request<SurveyEntry>(`${crmPath(org)}/survey-entries/${enc(entry)}/revoke`, { method: 'POST', body: {} });
export const deleteSurveyEntry = (org: string, entry: string) => request<{ ok: boolean }>(`${crmPath(org)}/survey-entries/${enc(entry)}`, { method: 'DELETE' });
export const surveysPath = (org: string) => `${crmPath(org)}/surveys`;
/** The options as somebody writes them, one a line: "Name", or "Name | https://…" for one with a picture. Each once. */
export function choicesOf(lines: readonly string[]) {
  const pictures = new Map<string, string>();
  for (const line of lines) {
    const at = line.lastIndexOf('|');
    const url = line.slice(at + 1).trim();
    const pictured = at >= 0 && /^https:\/\/\S+$/.test(url);
    const name = (pictured ? line.slice(0, at) : line).trim();
    if (name && !pictures.has(name)) pictures.set(name, pictured ? url : '');
  }
  return { options: [...pictures.keys()], pictures: [...pictures.values()] };
}
export const saveSurvey = (org: string, input: SurveyInput, id?: string) =>
  request<Survey>(id ? `${surveysPath(org)}/${enc(id)}` : surveysPath(org), { method: id ? 'PUT' : 'POST', body: { ...input, questions: input.questions.map((q) => ({ ...q, ...choicesOf(q.options) })) } });
export const deleteSurvey = (org: string, id: string) => request<{ ok: boolean }>(`${surveysPath(org)}/${enc(id)}`, { method: 'DELETE' });

// ---- Website pages ----

export type WebsitePage = {
  id: string; lead: string; url: string; title: string | null; status: 'DISCOVERED' | 'FETCHED' | 'ERROR'; httpStatus: number | null;
  contentText: string | null; contentChars: number; error: string | null; fetchedAt: string | null; createdAt: string | null; updatedAt: string | null;
};
export type WebsitePages = { website: string | null; pages: WebsitePage[]; unfetched: number; limit: { min: number; max: number; initial: number } };
export const websitePagesPath = (org: string, id: string) => `${lead(org, id)}/website-pages`;
export const scrapeWebsite = (org: string, id: string, limit: number) =>
  request<{ discovered: number; saved: number; pages: WebsitePage[] }>(websitePagesPath(org, id), { method: 'POST', body: { limit } });
export const fetchPageContent = (org: string, page: string) => request<WebsitePage>(`${crmPath(org)}/website-pages/${enc(page)}/fetch`, { method: 'POST', body: {} });
export const deleteWebsitePage = (org: string, page: string) => request<{ ok: boolean }>(`${crmPath(org)}/website-pages/${enc(page)}`, { method: 'DELETE' });

/** A token estimate, for a size line ("{tokens} tokens · {size} KB"). */
export const kb = (bytes: number) => (bytes / 1024).toFixed(1);
