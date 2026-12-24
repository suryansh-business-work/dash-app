/**
 * Who waits for a person: the bell on every page, a sound and a desktop notice when a chat comes into the queue, and
 * the switches for them. The switches count for this browser, because a sound belongs to a place, not to an account.
 */
import { NoticeBell, noticesChanged, request, sectionPath, useOrgStream, usePortal } from '@dashapp/platform-ui';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { markSeen, paths, type WaitingChat, type WaitingChats } from './api.ts';

const WHY: Record<string, string> = {
  handover: 'A bot gave this chat to a person', message: 'They wrote while bots are quiet', failed: 'The bot could not go on', lost: 'The bot did not understand the answers',
};
/** Why a chat waits, in words. */
export const waitsWhy = (why: string): string => WHY[why] ?? 'Waits for a person';

type Alerts = { sound: boolean; desktop: boolean };
const KEY = 'dashapp.agents.alerts';

export function readAlerts(): Alerts {
  try {
    return { sound: true, desktop: false, ...(JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<Alerts>) };
  } catch {
    return { sound: true, desktop: false };
  }
}

const canNotify = () => typeof Notification !== 'undefined';

/** Two short notes. Browsers without audio, or a page nobody clicked yet, stay silent. */
function ring() {
  if (typeof AudioContext === 'undefined') return;
  const audio = new AudioContext();
  const loud = audio.createGain();
  loud.gain.value = 0.07;
  loud.connect(audio.destination);
  const notes = [660, 880].map((pitch, i) => {
    const note = audio.createOscillator();
    note.frequency.value = pitch;
    note.connect(loud);
    note.start(audio.currentTime + i * 0.16);
    note.stop(audio.currentTime + i * 0.16 + 0.14);
    return note;
  });
  notes[1]!.onended = () => void audio.close();
}

const nameOf = (c: WaitingChat) => c.name || c.phone;
const chatHref = (org: string, id: string) => `${sectionPath(org, 'chats')}?chat=${encodeURIComponent(id)}`;

/** A notice of the computer itself, shown also while another window is in front. A click opens the chat. */
async function desktopNotice(org: string, chat: string) {
  const { items } = await request<WaitingChats>(paths.waiting(org));
  const found = items.find((c) => c.id === chat);
  // Somebody was faster.
  if (!found) return;
  const notice = new Notification(`${nameOf(found)} waits for a person`, { body: [waitsWhy(found.why), found.note].filter(Boolean).join(': '), tag: chat });
  notice.onclick = () => {
    window.focus();
    window.location.assign(chatHref(org, chat));
  };
}

/** The bell in the header: the chats that wait, on every page. It rings when one comes. */
export function WaitingBell() {
  const { org } = usePortal();
  useOrgStream({
    'agents.chat': (data) => {
      const { chat, rings } = data as { chat: string; rings: boolean };
      noticesChanged();
      if (!rings) return;
      const { sound, desktop } = readAlerts();
      if (sound) ring();
      // Without an answer the bell still tells.
      if (desktop && canNotify() && Notification.permission === 'granted') desktopNotice(org.slug, chat).catch(() => {});
    },
  }, { onResync: noticesChanged });
  return (
    <NoticeBell<WaitingChats>
      path={paths.waiting(org.slug)}
      read={(w) => ({
        unread: w.new,
        items: w.items.map((c) => ({
          id: c.id, title: `${nameOf(c)} waits for a person`, detail: [waitsWhy(c.why), c.note].filter(Boolean).join(': '), at: c.since, unread: c.new, href: chatHref(org.slug, c.id),
        })),
      })}
      onSeen={(w) => markSeen(org.slug, w.items[0]!.since)}
      page={`${sectionPath(org.slug, 'chats')}?view=waiting`}
    />
  );
}

/** How this browser tells about a chat that waits. */
export function AlertSwitches() {
  const [alerts, setAlerts] = useState(readAlerts);
  const [refused, setRefused] = useState(false);
  const save = (next: Partial<Alerts>) => {
    const all = { ...alerts, ...next };
    localStorage.setItem(KEY, JSON.stringify(all));
    setAlerts(all);
  };
  const desktop = async (on: boolean) => {
    const allowed = !on || (await Notification.requestPermission()) === 'granted';
    setRefused(!allowed);
    save({ desktop: on && allowed });
  };
  return (
    <Stack>
      <Stack direction="row" sx={{ flexWrap: 'wrap', columnGap: 1 }}>
        <FormControlLabel control={<Switch size="small" checked={alerts.sound} onChange={(_, on) => save({ sound: on })} />} label="Sound when a chat waits" />
        {canNotify() && <FormControlLabel control={<Switch size="small" checked={alerts.desktop} onChange={(_, on) => void desktop(on)} />} label="Desktop notice" />}
      </Stack>
      {refused && <Typography variant="caption" color="error" role="alert">This browser does not allow notices from DashApp. Allow them in the settings of the browser first.</Typography>}
    </Stack>
  );
}
