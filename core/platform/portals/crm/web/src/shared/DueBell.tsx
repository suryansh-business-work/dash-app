/** The bell of the CRM: reminders and activities that fell due, and follow-ups up to today. */
import EventNote from '@mui/icons-material/EventNoteOutlined';
import { NoticeBell, request, sectionPath, usePortal } from '@dashapp/platform-ui';
import { crmPath } from '../api.ts';

type Due = { items: Array<{ id: string; title: string; detail: string; at: string; unread: boolean; path: string }>; unread: number };

export function DueBell() {
  const { org } = usePortal();
  const path = `${crmPath(org.slug)}/due`;
  return (
    <NoticeBell<Due>
      name="Reminders"
      icon={EventNote}
      path={path}
      read={(a) => ({ unread: a.unread, items: a.items.map((i) => ({ ...i, href: `/o/${org.slug}${i.path}` })) })}
      onSeen={(a) => request(path, { method: 'PUT', body: { at: a.items[0]!.at } })}
      page={sectionPath(org.slug, 'reminders')}
    />
  );
}
