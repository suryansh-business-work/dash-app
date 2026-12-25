/** What the page says of itself to browsers, search engines and messengers while somebody moves around. The server put the same tags into the page it sent. */
import { useEffect } from 'react';
import { useStore } from './api.ts';

const SITE = window.location.origin;

/** One tag of the head, made when it is missing and gone when it has nothing to say. */
function tag(selector: string, make: () => Element, key: string, value: string): void {
  const found = document.head.querySelector(selector);
  if (!value) {
    found?.remove();
    return;
  }
  const el = found ?? document.head.appendChild(make());
  el.setAttribute(key, value);
}

function meta(key: 'name' | 'property', name: string, value: string): void {
  tag(`meta[${key}="${name}"]`, () => {
    const el = document.createElement('meta');
    el.setAttribute(key, name);
    return el;
  }, 'content', value);
}

type About = {
  text?: string | null;
  /** The page's one address inside the shop, without what only sorts or filters. The path when left out. */
  at?: string;
  /** Not for search engines: carts, accounts and searches. */
  hidden?: boolean;
  /** A photo of the shop. */
  photo?: string | null;
};

/** The browser's title, and what search engines and messengers show of the page. */
export function useTitle(title: string, { text, at, hidden = false, photo }: About = {}): void {
  const { facts, org, image } = useStore();
  const full = title ? `${title} | ${facts.name}` : facts.seoTitle || facts.name;
  const about = text || facts.seoDescription || facts.tagline;
  const url = SITE + (at === undefined ? window.location.pathname : `/p/${org}${at}`);
  const unseen = hidden || facts.testOn;
  const chosen = photo || facts.sharePicture;
  const picture = chosen ? image(chosen) : facts.logo;
  useEffect(() => {
    document.title = full;
    meta('name', 'description', about);
    meta('name', 'robots', unseen ? 'noindex' : '');
    meta('property', 'og:title', full);
    meta('property', 'og:description', about);
    meta('property', 'og:url', url);
    meta('property', 'og:image', picture ? new URL(picture, SITE).href : '');
    tag('link[rel="canonical"]', () => Object.assign(document.createElement('link'), { rel: 'canonical' }), 'href', unseen ? '' : url);
  }, [full, about, url, unseen, picture]);
}

const FACTS = 'script[type="application/ld+json"]';

/** The facts of a product as search engines read them, as long as its page is open. */
export function useFacts(data: readonly unknown[]): void {
  const text = JSON.stringify(data);
  useEffect(() => {
    document.head.querySelectorAll(FACTS).forEach((el) => el.remove());
    const added = (JSON.parse(text) as unknown[]).map((one) => {
      const el = document.createElement('script');
      el.type = 'application/ld+json';
      el.textContent = JSON.stringify(one);
      return document.head.appendChild(el);
    });
    return () => added.forEach((el) => el.remove());
  }, [text]);
}
