/** On every Support page: says that this person is here, so that new chats can go to them, and tells them when one does. */
import { notify, useOrgStream, usePortal } from '@dashapp/platform-ui';
import { useEffect } from 'react';
import { sayHere } from './api.ts';
import { chime } from './live.ts';

/** The server takes a page as closed after two and a half minutes without a word. */
export const HERE_MS = 60_000;

export function ChatDuty() {
  const { org } = usePortal();
  useEffect(() => {
    // Someone who takes no chats says it once a page. A word that is lost is said again a minute later.
    const say = () => sayHere(org.slug).then(({ takesChats }) => { if (!takesChats) clearInterval(timer); }, () => undefined);
    const timer = setInterval(say, HERE_MS);
    void say();
    return () => clearInterval(timer);
  }, [org.slug]);
  useOrgStream({
    'support.chat-assigned': (data) => {
      const chat = data as { chatNo: string; visitor: string };
      notify(`Chat ${chat.chatNo} from ${chat.visitor} is yours to answer.`);
      chime();
    },
  });
  return null;
}
