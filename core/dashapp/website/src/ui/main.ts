// Page behaviour for every page: theme, header, scroll reveal, tabs, attribution and forms.
// Each part starts only when its markup is on the page. Logic worth unit-testing lives in src/scripts.
import { bindContactForm, bindCounters, readInput } from '../scripts/contact';
import { BOOKING_RULES, BUILDER_CONTACT_RULES, CONTACT_RULES } from '../scripts/validate';
import { bookingMessage, dayParts, localZone, meetingDays, slotLabel, whenText, type Day } from '../scripts/meeting';
import {
  BUILDER_STEPS,
  builderSections,
  composeMessage,
  externalReferrer,
  formatContext,
  launchPlan,
  parseUtm,
  readBuilder,
  scopeNotes,
  stepError,
  withContext,
  type BuilderStep,
  type LeadContext,
  type Utm,
} from '../scripts/lead';

const root = document.documentElement;
const motion = () => root.classList.contains('motion');

// ---- Analytics hook: forwards to a tag manager when one is configured; otherwise only a DOM event. ----
type Props = Record<string, string | number>;
function track(event: string, props: Props = {}): void {
  const w = window as unknown as { dataLayer?: unknown[] };
  w.dataLayer?.push({ event, ...props });
  document.dispatchEvent(new CustomEvent('dashapp:track', { detail: { event, ...props } }));
}

// ---- Attribution: first-touch UTM and referrer for the session, plus the last CTA clicked. ----
const store = {
  get(key: string): string | null {
    try { return sessionStorage.getItem(key); } catch { return null; }
  },
  set(key: string, value: string): void {
    try { sessionStorage.setItem(key, value); } catch { /* storage blocked: attribution is best effort */ }
  },
};

function initAttribution(): void {
  if (store.get('lead-utm') === null) {
    store.set('lead-utm', JSON.stringify(parseUtm(location.search)));
    store.set('lead-ref', externalReferrer(document.referrer, location.host) ?? '');
  }
  document.addEventListener('click', (e) => {
    const el = (e.target as Element | null)?.closest<HTMLElement>('[data-cta]');
    if (!el) return;
    const cta = el.dataset['cta'] ?? '';
    store.set('lead-cta', cta);
    track('cta_click', { cta, page: location.pathname });
  });
}

function leadContext(): string {
  let utm: Utm = {};
  try { utm = JSON.parse(store.get('lead-utm') ?? '{}') as Utm; } catch { utm = {}; }
  const ctx: LeadContext = {
    page: location.pathname,
    cta: store.get('lead-cta') || null,
    utm,
    referrer: store.get('lead-ref') || null,
  };
  return formatContext(ctx);
}

// ---- Theme ----
function initTheme(): void {
  const button = document.querySelector<HTMLButtonElement>('[data-theme-toggle]');
  const label = () => (root.dataset['theme'] === 'dark' ? 'Switch to light theme' : 'Switch to dark theme');
  button?.setAttribute('aria-label', label());
  button?.addEventListener('click', () => {
    const next = root.dataset['theme'] === 'dark' ? 'light' : 'dark';
    root.dataset['theme'] = next;
    try { localStorage.setItem('theme', next); } catch { /* not saved */ }
    // Shared with the portals on *.dashapp.cloud, which read the same cookie.
    const domain = location.hostname.endsWith('dashapp.cloud') ? '; Domain=.dashapp.cloud' : '';
    const secure = location.protocol === 'https:' ? '; Secure' : '';
    document.cookie = `dashapp_theme=${next}; Path=/; Max-Age=31536000; SameSite=Lax${domain}${secure}`;
    button.setAttribute('aria-label', label());
    track('theme_change', { theme: next });
  });
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', (e) => {
    let saved: string | null = null;
    try { saved = localStorage.getItem('theme'); } catch { saved = null; }
    const shared = /(?:^|; )dashapp_theme=(light|dark)/.exec(document.cookie);
    if (!saved && !shared) root.dataset['theme'] = e.matches ? 'dark' : 'light';
  });
}

// ---- Header border once the page scrolls ----
function initHeader(): void {
  const header = document.querySelector('[data-header]');
  if (!header) return;
  const update = () => header.classList.toggle('is-scrolled', scrollY > 8);
  update();
  addEventListener('scroll', update, { passive: true });
  // Close the mobile menu after choosing a link on the same page.
  document.querySelectorAll<HTMLAnchorElement>('.menu__panel a').forEach((a) =>
    a.addEventListener('click', () => a.closest('details')?.removeAttribute('open')),
  );
}

// ---- Mega menus: one open at a time, hover on mouse devices, close on outside click, Escape or a link. ----
function initMega(): void {
  const menus = [...document.querySelectorAll<HTMLDetailsElement>('details.mega')];
  if (!menus.length) return;
  const closeAll = (except?: HTMLDetailsElement) => menus.forEach((m) => { if (m !== except) m.open = false; });
  const hover = matchMedia('(hover: hover) and (pointer: fine)');
  menus.forEach((menu) => {
    const summary = menu.querySelector('summary');
    let timer = 0;
    // Hover opens a panel; a click then pins it (instead of toggling it shut under the pointer), and a pinned
    // panel stays open when the pointer leaves until the visitor clicks elsewhere, presses Escape or clicks again.
    let byHover = false;
    let pinned = false;
    menu.addEventListener('toggle', () => {
      if (menu.open) {
        closeAll(menu);
        track('menu_open', { menu: menu.dataset['mega'] ?? '' });
      } else {
        byHover = false;
        pinned = false;
      }
    });
    summary?.addEventListener('click', (e) => {
      if (!byHover) return;
      e.preventDefault();
      byHover = false;
      pinned = true;
    });
    menu.addEventListener('pointerenter', (e) => {
      if (e.pointerType !== 'mouse' || !hover.matches) return;
      window.clearTimeout(timer);
      if (!menu.open) {
        menu.open = true;
        byHover = true;
      }
    });
    menu.addEventListener('pointerleave', (e) => {
      if (e.pointerType !== 'mouse' || !hover.matches || pinned) return;
      timer = window.setTimeout(() => { menu.open = false; }, 160);
    });
    menu.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || !menu.open) return;
      menu.open = false;
      summary?.focus();
    });
    menu.addEventListener('focusout', (e) => {
      if (!menu.contains(e.relatedTarget as Node | null)) menu.open = false;
    });
    menu.querySelectorAll('a').forEach((a) => a.addEventListener('click', () => { menu.open = false; }));
  });
  document.addEventListener('click', (e) => {
    if (!(e.target as Element | null)?.closest('details.mega')) closeAll();
  });
}

// ---- Home build floor: three.js, loaded as its own chunk only when the section comes near the viewport. ----
function initFloor(): void {
  const root = document.querySelector<HTMLElement>('[data-floor]');
  if (!root || !motion()) return;
  const fail = () => root.classList.add('floor--static');
  const probe = document.createElement('canvas');
  if (!(probe.getContext('webgl2') ?? probe.getContext('webgl'))) {
    fail();
    return;
  }
  const start = () => {
    import('./floor3d').then(({ startFloor }) => startFloor(root)).catch(fail);
  };
  if (!('IntersectionObserver' in window)) {
    start();
    return;
  }
  const io = new IntersectionObserver((entries) => {
    if (!entries.some((e) => e.isIntersecting)) return;
    io.disconnect();
    start();
  }, { rootMargin: '800px 0px' });
  io.observe(root);
}

// ---- Scroll reveal ----
function initReveal(): void {
  const items = document.querySelectorAll<HTMLElement>('.reveal');
  if (!motion() || !('IntersectionObserver' in window)) {
    items.forEach((el) => el.classList.add('is-in'));
    return;
  }
  const io = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        entry.target.classList.add('is-in');
        io.unobserve(entry.target);
      }
    },
    { rootMargin: '0px 0px -8% 0px', threshold: 0.08 },
  );
  items.forEach((el) => io.observe(el));
}

// ---- Tabs: [data-tabs] holds [role=tab] buttons that control [role=tabpanel] elements by id. ----
function initTabs(): void {
  document.querySelectorAll<HTMLElement>('[data-tabs]').forEach((group) => {
    const tabs = [...group.querySelectorAll<HTMLButtonElement>('[role="tab"]')].filter((t) => t.closest('[data-tabs]') === group);
    if (!tabs.length) return;
    let timer = 0;
    const select = (index: number, focus = false, user = false) => {
      tabs.forEach((tab, i) => {
        const on = i === index;
        tab.setAttribute('aria-selected', String(on));
        tab.tabIndex = on ? 0 : -1;
        const panel = document.getElementById(tab.getAttribute('aria-controls') ?? '');
        if (panel) panel.hidden = !on;
      });
      group.dataset['active'] = tabs[index]?.dataset['value'] ?? String(index);
      if (focus) tabs[index]?.focus();
      if (user) {
        stop();
        track('tab_select', { group: group.dataset['tabs'] ?? '', tab: tabs[index]?.textContent?.trim() ?? '' });
      }
    };
    const current = () => Math.max(0, tabs.findIndex((t) => t.getAttribute('aria-selected') === 'true'));
    const stop = () => {
      window.clearInterval(timer);
      timer = 0;
      group.removeAttribute('data-playing');
    };
    tabs.forEach((tab, i) => {
      tab.addEventListener('click', () => select(i, false, true));
      tab.addEventListener('keydown', (e) => {
        const last = tabs.length - 1;
        const keys: Record<string, number> = { ArrowRight: i === last ? 0 : i + 1, ArrowDown: i === last ? 0 : i + 1, ArrowLeft: i === 0 ? last : i - 1, ArrowUp: i === 0 ? last : i - 1, Home: 0, End: last };
        const to = keys[e.key];
        if (to === undefined) return;
        e.preventDefault();
        select(to, true, true);
      });
    });
    select(current());
    // Optional autoplay for showcase tabs; stops on the first interaction and never runs with reduced motion.
    const every = Number(group.dataset['autoplay'] ?? 0);
    if (every > 0 && motion()) {
      group.setAttribute('data-playing', '');
      const io = new IntersectionObserver(([entry]) => {
        window.clearInterval(timer);
        if (entry?.isIntersecting && group.hasAttribute('data-playing')) {
          timer = window.setInterval(() => select((current() + 1) % tabs.length), every);
        }
      });
      io.observe(group);
      group.addEventListener('pointerenter', stop, { once: true });
      group.addEventListener('focusin', stop, { once: true });
    }
  });
}

// ---- Ecosystem: choose modules, see the count. ----
function initEcosystem(): void {
  document.querySelectorAll<HTMLElement>('[data-eco]').forEach((eco) => {
    const boxes = [...eco.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')];
    const out = eco.querySelector('[data-eco-count]');
    const update = () => {
      const n = boxes.filter((b) => b.checked).length;
      if (out) out.textContent = `${n} of ${boxes.length} modules in this build`;
    };
    boxes.forEach((b) => b.addEventListener('change', () => {
      update();
      track('module_toggle', { module: b.value, on: b.checked ? 1 : 0 });
    }));
    update();
  });
}

// ---- Forms ----
const send = (url: string, init: RequestInit) => fetch(url, init);

function initContactForm(): void {
  const form = document.querySelector<HTMLFormElement>('#contact-form');
  if (!form) return;
  bindCounters(form);
  bindContactForm(form, send, {
    rules: CONTACT_RULES,
    toInput: (data) => {
      const input = readInput(data);
      return { ...input, message: withContext('Contact message', 'Message', input.message, leadContext()) };
    },
    onSuccess: () => track('lead_submitted', { form: 'contact' }),
  });
}

// ---- Consultation form: working-day slots in India time, shown in the visitor's zone (src/scripts/meeting.ts). ----
function slotButton(name: string, value: string, main: string, sub: string): HTMLLabelElement {
  const label = document.createElement('label');
  label.className = 'slot';
  const input = document.createElement('input');
  input.type = 'radio';
  input.name = name;
  input.value = value;
  const b = document.createElement('b');
  b.textContent = main;
  const small = document.createElement('small');
  small.textContent = sub;
  label.append(input, b, small);
  return label;
}

function initBookingForm(): void {
  const form = document.querySelector<HTMLFormElement>('#booking-form');
  if (!form) return;
  const zone = localZone();
  const slot = form.querySelector<HTMLInputElement>('#bk-slot')!;
  const dayBox = form.querySelector<HTMLElement>('[data-days]')!;
  const timeBox = form.querySelector<HTMLElement>('[data-times]')!;
  form.querySelector<HTMLInputElement>('#bk-timezone')!.value = zone;
  form.querySelectorAll('[data-zone]').forEach((n) => { n.textContent = zone; });
  form.querySelector('[data-slots-fallback]')?.remove();

  const days = meetingDays(new Date());
  const showTimes = (day: Day) => {
    slot.value = '';
    timeBox.replaceChildren(...day.slots.map((s) => {
      const { main, sub } = slotLabel(s, zone);
      return slotButton('time', s.toISOString(), main, sub);
    }));
  };
  const showDays = () => {
    dayBox.replaceChildren(...days.map((d) => slotButton('day', d.key, ...dayParts(d.key))));
    dayBox.querySelector('input')!.checked = true;
    showTimes(days[0]!);
  };
  dayBox.addEventListener('change', (e) => {
    showTimes(days.find((d) => d.key === (e.target as HTMLInputElement).value)!);
  });
  timeBox.addEventListener('change', (e) => {
    slot.value = (e.target as HTMLInputElement).value;
    // Lets the inline validation clear the "pick a time" message.
    slot.dispatchEvent(new Event('change'));
  });
  // A reset keeps hidden values, so start the pickers again.
  form.addEventListener('reset', () => setTimeout(showDays));
  showDays();

  bindCounters(form);
  bindContactForm(form, send, {
    prefix: 'bk',
    rules: BOOKING_RULES,
    toInput: (data) => {
      const input = readInput(data);
      const estimate = String(data.get('estimate') ?? '');
      return { ...input, message: bookingMessage({ slot: slot.value, timeZone: zone, message: input.message, estimate }, leadContext()) };
    },
    onSuccess: () => {
      track('lead_submitted', { form: 'consultation' });
      const status = form.querySelector('#bk-status')!;
      status.textContent = `Request sent for ${whenText(new Date(slot.value), zone)}. We will confirm by email with a meeting link.`;
    },
  });
}

// ---- Home films: their player and slider, in their own chunk. Without it the videos keep the browser's controls. ----
function initVideos(): void {
  const showcase = document.querySelector<HTMLElement>('[data-showcase]');
  if (!showcase) return;
  void import('./player').then(({ initShowcase }) => initShowcase(showcase, track));
}

// ---- Pricing estimate: its own chunk, loaded only on the page that has it. ----
function initPlanner(): void {
  const planner = document.querySelector<HTMLElement>('[data-planner]');
  if (!planner) return;
  import('./planner').then(({ startPlanner }) => startPlanner(planner, track)).catch(() => planner.classList.add('planner--static'));
}

function initBuilder(): void {
  const form = document.querySelector<HTMLFormElement>('#builder-form');
  if (!form) return;
  const steps = [...form.querySelectorAll<HTMLElement>('[data-step]')];
  const progress = form.querySelector<HTMLElement>('[data-progress]');
  const counter = form.querySelector<HTMLElement>('[data-step-count]');
  const back = form.querySelector<HTMLButtonElement>('[data-back]');
  const next = form.querySelector<HTMLButtonElement>('[data-next]');
  const submit = form.querySelector<HTMLButtonElement>('button[type="submit"]');
  const stepErr = form.querySelector<HTMLElement>('#mb-step-error');
  let index = 0;

  form.classList.add('is-stepped');
  const show = (i: number, focus: boolean) => {
    index = i;
    steps.forEach((s, n) => { s.hidden = n !== i; });
    const total = steps.length;
    if (progress) progress.style.setProperty('--p', String((i + 1) / total));
    if (counter) counter.textContent = `Step ${i + 1} of ${total}`;
    if (back) back.hidden = i === 0;
    if (next) next.hidden = i === total - 1;
    if (submit) submit.hidden = i !== total - 1;
    if (stepErr) stepErr.textContent = '';
    if (steps[i]?.dataset['step'] === 'review') renderReview();
    if (focus) steps[i]?.querySelector<HTMLElement>('h2')?.focus();
  };

  const renderReview = () => {
    const a = readBuilder(new FormData(form));
    const list = form.querySelector('[data-summary]');
    if (list) {
      list.replaceChildren(...builderSections(a).filter(([k]) => k !== 'Launch plan').map(([k, v]) => {
        const row = document.createElement('div');
        const dt = document.createElement('dt');
        const dd = document.createElement('dd');
        dt.textContent = k;
        dd.textContent = v || '–';
        row.append(dt, dd);
        return row;
      }));
    }
    const plan = form.querySelector('[data-plan]');
    if (plan) {
      plan.replaceChildren(...launchPlan(a.platforms).map((l) => {
        const tr = document.createElement('tr');
        [l.name, l.build, l.launch].forEach((t, n) => {
          const cell = document.createElement(n === 0 ? 'th' : 'td');
          if (n === 0) cell.setAttribute('scope', 'row');
          cell.textContent = t;
          tr.append(cell);
        });
        return tr;
      }));
    }
    const notes = form.querySelector('[data-notes]');
    if (notes) {
      const items = scopeNotes(a);
      notes.replaceChildren(...items.map((t) => Object.assign(document.createElement('li'), { textContent: t })));
      notes.closest('[data-notes-box]')?.toggleAttribute('hidden', items.length === 0);
    }
  };

  next?.addEventListener('click', () => {
    const step = steps[index]?.dataset['step'] as BuilderStep | undefined;
    const error = step && (BUILDER_STEPS as readonly string[]).includes(step) ? stepError(step, readBuilder(new FormData(form))) : null;
    if (error) {
      if (stepErr) stepErr.textContent = error;
      steps[index]?.querySelector<HTMLElement>('input, textarea, select')?.focus();
      return;
    }
    track('builder_step', { step: step ?? '', n: index + 1 });
    show(index + 1, true);
  });
  back?.addEventListener('click', () => show(index - 1, true));
  // Enter in a text field moves forward instead of submitting the whole form early.
  form.addEventListener('keydown', (e) => {
    const t = e.target as HTMLElement;
    if (e.key === 'Enter' && t instanceof HTMLInputElement && t.type !== 'checkbox' && t.type !== 'radio' && index < steps.length - 1) {
      e.preventDefault();
      next?.click();
    }
  });

  const done = form.parentElement?.querySelector<HTMLElement>('[data-builder-done]');
  bindCounters(form);
  bindContactForm(form, send, {
    prefix: 'mb',
    rules: BUILDER_CONTACT_RULES,
    toInput: (data) => {
      const input = readInput(data);
      return { ...input, message: composeMessage('MVP enquiry', builderSections(readBuilder(data)), leadContext()) };
    },
    onSuccess: () => {
      track('lead_submitted', { form: 'mvp-builder' });
      if (done) {
        done.hidden = false;
        form.hidden = true;
        done.querySelector<HTMLElement>('h2')?.focus();
      }
    },
  });
  show(0, false);
}

initTheme();
initHeader();
initMega();
initFloor();
initAttribution();
initReveal();
initTabs();
initEcosystem();
initContactForm();
initPlanner();
initVideos();
initBookingForm();
initBuilder();
