/*
 * Website tracking for the Analytics portal. One tag on every page:
 *
 *   <script defer src="https://<portal>/tracker.js" data-key="pak_…"></script>
 *
 * Counts page views (also in single-page apps), clicks and where on the page they were, how far a page is scrolled, rage
 * clicks, script errors and time in front, with where the visit came from. No cookie is set and nothing is read from form fields. A browser that sends Do Not Track or Global
 * Privacy Control is never tracked; with data-consent="required" nothing is stored or sent before
 * dashapp.consent(true).
 *
 *   dashapp.track('purchase', { value: 499 })   an event of your own (snake_case)
 *   dashapp.identify('customer-17')             who signed in; dashapp.reset() when they sign out
 *   dashapp.identify('customer-17', { name, email, phone })   the same, when your organization keeps names
 *   dashapp.consent(true)                       the visitor agreed; false forgets them and stops
 *
 * data-track="buy-button" names an element (its clicks, and how long it was at least half in view, are counted),
 * data-private on an element keeps its clicks out and it unwatched. data-version="2.1.0" on the
 * tag tells the version of your site. A Google tag set for this website in the portal is loaded too, after the same
 * consent.
 */
(function () {
  'use strict';

  var script = document.currentScript;
  var key = script && script.getAttribute('data-key');
  if (!key || (window.dashapp && window.dashapp.track)) return;

  var ENDPOINT = script.getAttribute('data-endpoint') || new URL('/api/analytics/ingest', script.src).href;
  var ASKS = script.getAttribute('data-consent') === 'required';
  var VERSION = (script.getAttribute('data-version') || '').slice(0, 40);
  var HOUR_MS = 60 * 60 * 1000;
  var IDLE_MS = 30 * 60 * 1000;
  var SEND_MS = 5000;
  var RETRY_MS = 30000;
  var BATCH = 20;
  var MAX_WAITING = 200;
  var MAX_ERRORS = 10;

  var memory = {};
  function read(name) {
    try { return localStorage.getItem('dashapp.' + name); } catch { return memory[name] || null; }
  }
  function write(name, value) {
    memory[name] = value;
    try {
      if (value === null) localStorage.removeItem('dashapp.' + name);
      else localStorage.setItem('dashapp.' + name, value);
    } catch { /* A browser that keeps nothing: this page's memory does. */ }
  }

  function id() {
    if (window.crypto && crypto.randomUUID) return crypto.randomUUID();
    return Date.now().toString(36) + Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2);
  }

  var refused = navigator.doNotTrack === '1' || navigator.globalPrivacyControl === true;
  function allowed() {
    var said = read('consent');
    return !refused && said !== 'no' && (!ASKS || said === 'yes');
  }

  // ---- The visit ----

  function host(address) {
    try { return new URL(address).hostname; } catch { return ''; }
  }

  function tags() {
    var q = new URLSearchParams(location.search);
    var t = {
      utmSource: q.get('utm_source'), utmMedium: q.get('utm_medium'), utmCampaign: q.get('utm_campaign'),
      utmTerm: q.get('utm_term'), utmContent: q.get('utm_content'),
    };
    if (!t.utmSource && !t.utmMedium) {
      if (q.get('gclid') || q.get('gbraid') || q.get('wbraid')) { t.utmSource = 'google'; t.utmMedium = 'cpc'; }
      else if (q.get('msclkid')) { t.utmSource = 'bing'; t.utmMedium = 'cpc'; }
    }
    var out = {};
    Object.keys(t).forEach(function (k) { if (t[k]) out[k] = t[k].slice(0, 120); });
    return out;
  }

  function newContext() {
    var c = tags();
    if (document.referrer && host(document.referrer) !== location.hostname) c.referrer = document.referrer.slice(0, 2000);
    c.landingPath = location.pathname.slice(0, 600);
    c.language = (navigator.language || '').slice(0, 35);
    try { c.timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone; } catch { /* Not told. */ }
    return c;
  }

  /** The visit now: the stored one, or a new one after half an hour of quiet or when another campaign brought them. */
  function visit(arriving) {
    var s = null;
    try { s = JSON.parse(read('session')); } catch { /* Not ours: a new one. */ }
    var t = arriving ? tags() : {};
    var other = s && (t.utmSource || t.utmCampaign) && (t.utmSource !== s.context.utmSource || t.utmCampaign !== s.context.utmCampaign);
    if (!s || !s.id || !s.context || Date.now() - s.at > IDLE_MS || other) s = { id: id(), context: newContext() };
    s.at = Date.now();
    write('session', JSON.stringify(s));
    return s;
  }

  function visitor() {
    var v = read('visitor');
    if (!v) { v = id(); write('visitor', v); }
    return v;
  }

  // ---- Sending ----

  var waiting = [];
  var timer = null;
  var sending = false;
  // What was already told about who signed in.
  var told = null;

  function plan(ms) {
    if (!timer) timer = setTimeout(function () { timer = null; send(); }, ms);
  }

  function send() {
    if (!waiting.length || sending || !allowed()) return;
    // One batch is one visit's: what the context says is true of every event in it.
    var first = waiting[0];
    var n = 0;
    while (n < waiting.length && n < BATCH && waiting[n].visit.id === first.visit.id && waiting[n].user === first.user) n += 1;
    var batch = waiting.splice(0, n);
    var body = { deviceId: first.device, context: first.visit.context, events: batch.map(function (w) { return w.event; }) };
    if (first.user) body.userId = first.user;
    var person = first.user && first.person !== told ? first.person : null;
    if (person) body.person = JSON.parse(person);
    sending = true;
    fetch(ENDPOINT, {
      method: 'POST', mode: 'cors', credentials: 'omit', keepalive: true,
      headers: { 'content-type': 'application/json', 'x-analytics-key': key },
      body: JSON.stringify(body),
    }).then(function (res) {
      return res.status === 429 || res.status >= 500;
    }, function () { return true; }).then(function (again) {
      sending = false;
      // Every event has its own id, so one that did arrive is not counted twice.
      if (again) { waiting = batch.concat(waiting).slice(0, MAX_WAITING); plan(RETRY_MS); }
      else {
        if (person) told = person;
        if (waiting.length) send();
      }
    });
  }

  function add(name, fields, arriving) {
    if (!allowed()) return;
    var s = visit(arriving);
    var event = {
      eventName: name, clientEventId: id(), sessionId: s.id, occurredAt: new Date().toISOString(),
      platform: /Mobi/.test(navigator.userAgent) ? 'mweb' : 'web',
      screenName: screen, path: location.pathname.slice(0, 600), title: document.title.slice(0, 180),
    };
    if (VERSION) event.appVersion = VERSION;
    Object.keys(fields || {}).forEach(function (k) { if (fields[k] !== undefined && fields[k] !== '') event[k] = fields[k]; });
    if (waiting.length < MAX_WAITING) waiting.push({ event: event, visit: s, device: visitor(), user: read('user'), person: read('person') });
    if (waiting.length >= BATCH) send(); else plan(SEND_MS);
  }

  // ---- Pages and time in front ----

  var screen = '';
  var since = document.visibilityState === 'hidden' ? null : Date.now();

  /** The time this page was in front since it was last asked. */
  function spent() {
    var ms = since === null ? 0 : Date.now() - since;
    since = document.visibilityState === 'hidden' ? null : Date.now();
    return Math.max(0, Math.round(ms));
  }

  /** Part of a whole in percent, with one decimal, between 0 and 100. */
  function share(part, whole) { return Math.round(Math.min(1, Math.max(0, part / whole)) * 1000) / 10; }

  // The furthest down this page was seen, in percent of its height.
  var seen = 0;
  function look() {
    var height = document.documentElement.scrollHeight;
    if (height) seen = Math.max(seen, share(window.scrollY + window.innerHeight, height));
  }
  addEventListener('scroll', look, { passive: true });
  function depth() { return seen ? { scroll_depth: seen } : undefined; }

  // ---- Named parts of a page that were in view ----

  // Each [data-track] element (at most 40 a page): for how long at least half of it was in view, and where on the page it lies.
  var MAX_PARTS = 40;
  var SEEN_MS = 500;
  var parts = [];
  var watcher = null;

  function stop(p, now) {
    if (p.since) { p.ms += now - p.since; p.since = 0; }
  }

  /** Tells each part that was in view long enough, and starts counting again for those still in view. */
  function flushParts() {
    var now = Date.now();
    var root = document.documentElement;
    parts.forEach(function (p) {
      stop(p, now);
      if (p.ms >= SEEN_MS && root.scrollWidth && root.scrollHeight) {
        var r = p.el.getBoundingClientRect();
        var box = { exposure_ms: Math.round(p.ms), page_w: root.scrollWidth, page_h: root.scrollHeight };
        if (r.width > 0 && r.height > 0) {
          box.box_x = share(r.left + window.scrollX, root.scrollWidth);
          box.box_y = share(r.top + window.scrollY, root.scrollHeight);
          box.box_w = share(r.width, root.scrollWidth);
          box.box_h = share(r.height, root.scrollHeight);
        }
        add('component_view', { elementId: p.name, properties: box });
      }
      p.ms = 0;
      if (p.on && document.visibilityState !== 'hidden') p.since = now;
    });
  }

  function watchParts() {
    if (typeof IntersectionObserver !== 'function') return;
    if (watcher) watcher.disconnect();
    parts = [];
    watcher = new IntersectionObserver(function (entries) {
      var now = Date.now();
      entries.forEach(function (entry) {
        var p = parts.filter(function (one) { return one.el === entry.target; })[0];
        if (!p) return;
        p.on = entry.intersectionRatio >= 0.5;
        if (p.on && !p.since && document.visibilityState !== 'hidden') p.since = now;
        else if (!p.on) stop(p, now);
      });
    }, { threshold: [0, 0.5] });
    var names = {};
    document.querySelectorAll('[data-track]').forEach(function (el) {
      var name = (el.getAttribute('data-track') || '').slice(0, 120);
      if (!name || names[name] || parts.length >= MAX_PARTS || el.closest('[data-private]')) return;
      names[name] = true;
      parts.push({ el: el, name: name, on: false, since: 0, ms: 0 });
      watcher.observe(el);
    });
  }

  function page() {
    var next = location.pathname.slice(0, 120);
    if (next === screen) return;
    var before = screen;
    var ms = spent();
    flushParts();
    screen = next;
    // The app draws the new page right after the address changes.
    setTimeout(watchParts, 400);
    add('screen_view', before ? { previousScreen: before, durationMs: ms, properties: depth() } : {}, !before);
    seen = 0;
  }

  ['pushState', 'replaceState'].forEach(function (name) {
    var original = history[name];
    history[name] = function () {
      // Before the app draws the next page over this one.
      look();
      var out = original.apply(this, arguments);
      // The app sets the new title right after the address.
      setTimeout(page, 0);
      return out;
    };
  });
  addEventListener('popstate', function () { look(); setTimeout(page, 0); });

  document.addEventListener('visibilitychange', function () {
    if (document.visibilityState === 'hidden') {
      look();
      flushParts();
      add('app_background', { durationMs: spent(), properties: depth() });
      send();
    } else {
      since = Date.now();
      parts.forEach(function (p) { if (p.on && !p.since) p.since = since; });
    }
  });
  addEventListener('pagehide', send);
  // Somebody put the website on their phone or computer as an app.
  addEventListener('appinstalled', function () { add('app_install'); });

  // ---- Clicks and errors ----

  /** Where on the whole page a click was, in percent from its left and top; a click by keyboard has no place. */
  function place(e) {
    var root = document.documentElement;
    if ((!e.clientX && !e.clientY) || !root.scrollWidth || !root.scrollHeight) return undefined;
    return { click_x: share(e.clientX + window.scrollX, root.scrollWidth), click_y: share(e.clientY + window.scrollY, root.scrollHeight) };
  }

  var last = { el: null, at: 0, times: 0 };
  document.addEventListener('click', function (e) {
    var el = e.target instanceof Element && e.target.closest('[data-track], a, button, [role="button"], [role="menuitem"], [role="tab"], input[type="submit"], summary');
    if (!el || el.closest('[data-private]')) return;
    var href = el.tagName === 'A' && /^(https?|mailto|tel):/.test(el.href) ? el.href.split(/[?#]/)[0].slice(0, 2000) : undefined;
    var fields = {
      elementId: (el.getAttribute('data-track') || el.id || '').slice(0, 120),
      elementType: el.tagName.toLowerCase(),
      elementName: (el.getAttribute('aria-label') || el.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 80),
      targetHref: href,
      properties: place(e),
    };
    add('element_click', fields);
    var now = Date.now();
    last = last.el === el && now - last.at < 1000 ? { el: el, at: now, times: last.times + 1 } : { el: el, at: now, times: 1 };
    if (last.times === 3) add('rage_click', fields);
  }, true);

  var errors = 0;
  function failed(error, where) {
    if (errors >= MAX_ERRORS) return;
    errors += 1;
    add('render_error', { properties: { error_name: (error && error.name) || 'Error', where: where } });
  }
  addEventListener('error', function (e) {
    // A picture that did not load also ends here, without an error.
    if (e.error || e.lineno) failed(e.error, (e.filename || '').split(/[?#]/)[0].split('/').pop() + ':' + (e.lineno || 0));
  });
  addEventListener('unhandledrejection', function (e) { failed(e.reason, 'promise'); });

  // ---- The Google tag the organization set for this website ----

  var googleTag = '';
  function load(tag) {
    if (!/^(G|GT|AW)-[A-Z0-9]{4,20}$/.test(tag || '') || !allowed()) return;
    googleTag = tag;
    window['ga-disable-' + tag] = false;
    // The page loads it by itself, or it was loaded before.
    if (document.querySelector('script[src*="googletagmanager.com"][src*="' + tag + '"]')) return;
    window.dataLayer = window.dataLayer || [];
    window.gtag = window.gtag || function () { window.dataLayer.push(arguments); };
    window.gtag('js', new Date());
    window.gtag('config', tag);
    var el = document.createElement('script');
    el.async = true;
    el.src = 'https://www.googletagmanager.com/gtag/js?id=' + tag;
    document.head.appendChild(el);
  }
  function google() {
    if (!allowed()) return;
    var kept = null;
    try { kept = JSON.parse(read('site')); } catch { /* Not ours: asked again. */ }
    if (kept && Date.now() - kept.at < HOUR_MS) { load(kept.tag); return; }
    fetch(new URL('site', ENDPOINT).href, { mode: 'cors', credentials: 'omit', headers: { 'x-analytics-key': key } }).then(function (res) {
      return res.ok ? res.json() : {};
    }).then(function (site) {
      if (!allowed()) return;
      write('site', JSON.stringify({ at: Date.now(), tag: site.googleTag || '' }));
      load(site.googleTag);
    }).catch(function () { /* Without it, tracking goes on. */ });
  }

  // ---- What the website may call ----

  function forget() {
    waiting = [];
    told = null;
    ['visitor', 'session', 'user', 'person'].forEach(function (name) { write(name, null); });
  }

  window.dashapp = {
    track: function (name, properties) {
      if (/^[a-z][a-z0-9_]{1,63}$/.test(name)) add(name, { properties: properties || {} });
      else console.warn('dashapp.track: event names are snake_case, like "purchase".');
    },
    identify: function (user, who) {
      if (!allowed() || !user) return;
      var person = {};
      [['name', 120], ['email', 254], ['phone', 40]].forEach(function (f) {
        var value = who && who[f[0]] ? String(who[f[0]]).trim().slice(0, f[1]) : '';
        if (value) person[f[0]] = value;
      });
      write('user', String(user).slice(0, 120));
      write('person', Object.keys(person).length ? JSON.stringify(person) : null);
    },
    reset: function () { send(); forget(); },
    consent: function (yes) {
      write('consent', yes ? 'yes' : 'no');
      if (!yes) {
        forget();
        write('site', null);
        if (googleTag) window['ga-disable-' + googleTag] = true;
        return;
      }
      screen = '';
      page();
      google();
    },
  };
  page();
  google();
})();
