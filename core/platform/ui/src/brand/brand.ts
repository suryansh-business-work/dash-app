import { createContext, useContext, useLayoutEffect } from 'react';
import type { Brand, SessionOrg } from '../types.ts';

/** The name an organization shows: the one of its brand, else its own. */
export const brandName = (org: Pick<SessionOrg, 'name' | 'brand'>): string => org.brand?.name || org.name;

/** `ColorModeProvider` takes the brand of the open organization here. */
export const WearBrand = createContext<(brand: Brand | null) => void>(() => {});

/** Shows the portal in the colours and with the tab icon of `brand` while the component is there. */
export function useBrand(brand: Brand | null): void {
  const wear = useContext(WearBrand);
  useLayoutEffect(() => {
    wear(brand);
    return () => wear(null);
  }, [wear, brand]);

  const icon = brand?.favicon;
  useLayoutEffect(() => {
    const link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
    if (!icon || !link) return undefined;
    const [href, type] = [link.getAttribute('href'), link.getAttribute('type')];
    link.setAttribute('href', icon);
    link.removeAttribute('type');
    return () => {
      link.setAttribute('href', href ?? '');
      if (type) link.setAttribute('type', type);
    };
  }, [icon]);
}
